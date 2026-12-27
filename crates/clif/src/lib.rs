//! session's Cranelift backend: rebuilds the instruction sequence recorded by minclif's FunctionBuilder (in the order acg called it)
//! as Cranelift IR and compiles it. acg, the cache and .o writing are the same ones minclif uses, so
//! the backends alone can be compared with "the same frontend, the same instruction sequence" (minclif and Cranelift).
//!
//! It returns the same shape as minclif: (machine code, relocations (name, ELF kind), trap locations and numbers).
//! zustc itself cannot compile it (it uses cranelift), so it is not part of the self-host.

use minclif::{FMap, FSet};
use std::borrow::Cow;

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::{FloatCC as CFloatCC, IntCC as CIntCC};
use cranelift_codegen::ir::{
    self, AbiParam, ArgumentPurpose, ExtFuncData, ExternalName, InstBuilder, MemFlagsData, Signature, StackSlotData, StackSlotKind, TrapCode,
    UserExternalName, UserFuncName, types,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa};
use cranelift_codegen::{Context, RelocTarget, binemit::Reloc as CReloc, settings, settings::Configurable};
use cranelift_frontend::{FunctionBuilder as CBuilder, FunctionBuilderContext, Variable};

use minclif::{FloatCC, FunctionBuilder, IntCC, Op, Reloc, StackSlot, Type, VBits};

mod known_branches;
mod simd;
use simd::{PART, nparts};

/// The architecture a recording is compiled for: the host's (x86-64) or AArch64 (`--target aarch64-unknown-linux-gnu`)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X86_64,
    Aarch64,
}

/// Cranelift ISA (opt: speed if -O, fast_ra: single_pass register allocation)
pub fn make_isa(opt: bool, fast_ra: bool) -> OwnedTargetIsa {
    make_isa_for(Arch::X86_64, opt, fast_ra)
}

/// Cranelift ISA for arch: x86-64 is the host's (cranelift_native), AArch64 Cranelift's defaults for
/// aarch64-unknown-linux-gnu (ARMv8.0: what any AArch64 Linux runs)
pub fn make_isa_for(arch: Arch, opt: bool, fast_ra: bool) -> OwnedTargetIsa {
    let mut f = settings::builder();
    f.set("opt_level", if opt { "speed" } else { "none" }).unwrap();
    f.set("regalloc_algorithm", if fast_ra { "single_pass" } else { "backtracking" }).unwrap();
    f.set("is_pic", "true").unwrap();
    f.set("unwind_info", "false").unwrap();
    f.set("enable_llvm_abi_extensions", "true").unwrap();
    // (IR verification took 18% of compilation: off by default. ZUSTC_CLIF_VERIFY=1 turns it on)
    f.set("enable_verifier", if std::env::var_os("ZUSTC_CLIF_VERIFY").is_some() { "true" } else { "false" }).unwrap();
    if arch == Arch::Aarch64 {
        let ib = cranelift_codegen::isa::lookup_by_name("aarch64-unknown-linux-gnu").unwrap();
        return ib.finish(settings::Flags::new(f)).unwrap();
    }
    let mut ib = cranelift_native::builder().unwrap();
    // (no AVX-512: no 512-bit registers are used, and with it Cranelift picks EVEX forms for some 128-bit
    // instructions (vpsraq for an i64x2 shift), which CPUs without AVX-512 and valgrind do not run.
    // ZUSTC_CLIF_AVX512=1 keeps what the CPU has)
    if std::env::var_os("ZUSTC_CLIF_AVX512").is_none() {
        for k in ["has_avx512bitalg", "has_avx512dq", "has_avx512f", "has_avx512vbmi", "has_avx512vl", "has_avx512vnni"] {
            let _ = ib.set(k, "false");
        }
    }
    ib.finish(settings::Flags::new(f)).unwrap()
}

thread_local! {
    static CTXS: std::cell::RefCell<Option<(Context, FunctionBuilderContext)>> = const { std::cell::RefCell::new(None) };
    static ISA: std::cell::RefCell<Option<(Arch, bool, bool, OwnedTargetIsa)>> = const { std::cell::RefCell::new(None) };
    /// the register allocator's buffers, reused from one fn to the next (-O lowers through the ISA, not ctx.compile)
    static REGALLOC: std::cell::RefCell<regalloc2::Ctx> = std::cell::RefCell::new(regalloc2::Ctx::default());
    static STENCILS: std::cell::RefCell<Stencils> = Default::default();
}

#[derive(Default)]
struct Stencils {
    seen_sizes: [u64; 32],
    entries: FMap<u64, (ir::function::FunctionStencil, cranelift_codegen::CompiledCodeStencil)>,
    instructions: usize,
}

/// Instantiations of a generic fn often differ only in the names of their
/// callees. Share lowering and register allocation, binding names and source
/// locations afresh. As in Cranelift's incremental cache, the stencil holds
/// all inputs to code generation apart from the target and its settings.
fn lower(ctx: &mut Context, isa: &dyn cranelift_codegen::isa::TargetIsa) -> Result<cranelift_codegen::CompiledCode, String> {
    use std::hash::{Hash, Hasher};
    let compile = |ctx: &mut Context| ctx.compile_stencil(isa, &mut ControlPlane::default()).map_err(|e| format!("cranelift: {e:?}"));
    let n = ctx.func.dfg.num_insts();
    STENCILS.with(|cell| {
        let mut cache = cell.borrow_mut();
        // Avoid hashing or copying one-off bodies, particularly on small
        // incremental builds. Only record sizes seen at least twice.
        let repeated = if let Some(word) = cache.seen_sizes.get_mut(n / 64) {
            let bit = 1 << (n % 64);
            let seen = *word & bit != 0;
            *word |= bit;
            seen
        } else {
            false
        };
        if !repeated {
            return Ok(compile(ctx)?.apply_params(&ctx.func.params));
        }
        let mut hasher = minclif::FxHasher::default();
        ctx.func.stencil.hash(&mut hasher);
        let key = hasher.finish();
        if let Some((input, output)) = cache.entries.get(&key)
            && *input == ctx.func.stencil
        {
            return Ok(output.clone().apply_params(&ctx.func.params));
        }
        // compile_stencil mutates the IR. Keep its input for exact comparison
        // on a later lookup, bounding the total IR retained on each thread.
        let input = ctx.func.stencil.clone();
        let code = compile(ctx)?;
        if cache.entries.len() >= 1024 || cache.instructions + n > 64 * 1024 {
            cache.entries.clear();
            cache.instructions = 0;
        }
        cache.instructions += n;
        cache.entries.insert(key, (input, code.clone()));
        Ok(code.apply_params(&ctx.func.params))
    })
}

fn ty(t: Type) -> ir::Type {
    match t {
        Type::I8 => types::I8,
        Type::I16 => types::I16,
        Type::I32 => types::I32,
        Type::I64 => types::I64,
        Type::I128 => types::I128,
        Type::F32 => types::F32,
        Type::F64 => types::F64,
        // (a vector is held in 128-bit parts: simd.rs)
        Type::Vec(_) => PART,
    }
}

/// The Cranelift types a value of type t is held in (a vector: its 128-bit parts)
fn ctys(t: Type) -> Vec<ir::Type> {
    vec![ty(t); nparts(t)]
}

fn icc(c: IntCC) -> CIntCC {
    match c {
        IntCC::Equal => CIntCC::Equal,
        IntCC::NotEqual => CIntCC::NotEqual,
        IntCC::SignedLessThan => CIntCC::SignedLessThan,
        IntCC::SignedLessThanOrEqual => CIntCC::SignedLessThanOrEqual,
        IntCC::SignedGreaterThan => CIntCC::SignedGreaterThan,
        IntCC::SignedGreaterThanOrEqual => CIntCC::SignedGreaterThanOrEqual,
        IntCC::UnsignedLessThan => CIntCC::UnsignedLessThan,
        IntCC::UnsignedLessThanOrEqual => CIntCC::UnsignedLessThanOrEqual,
        IntCC::UnsignedGreaterThan => CIntCC::UnsignedGreaterThan,
        IntCC::UnsignedGreaterThanOrEqual => CIntCC::UnsignedGreaterThanOrEqual,
    }
}

fn fcc(c: FloatCC) -> CFloatCC {
    match c {
        FloatCC::Equal => CFloatCC::Equal,
        FloatCC::NotEqual => CFloatCC::NotEqual,
        FloatCC::LessThan => CFloatCC::LessThan,
        FloatCC::LessThanOrEqual => CFloatCC::LessThanOrEqual,
        FloatCC::GreaterThan => CFloatCC::GreaterThan,
        FloatCC::GreaterThanOrEqual => CFloatCC::GreaterThanOrEqual,
        FloatCC::Unordered => CFloatCC::Unordered,
    }
}

/// Makes machine code from a minclif recording. zero: slots zeroed at the entry
pub fn compile(fb: &FunctionBuilder, zero: &[StackSlot], opt: bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    compile_for(Arch::X86_64, fb, zero, opt)
}

/// compile for AArch64 Linux: the same lowering, AArch64 machine code and ELF relocation types
pub fn compile_aarch64(fb: &FunctionBuilder, zero: &[StackSlot], opt: bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    compile_for(Arch::Aarch64, fb, zero, opt)
}

fn compile_for(arch: Arch, fb: &FunctionBuilder, zero: &[StackSlot], opt: bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    let fast_ra = std::env::var_os("ZUSTC_CLIF_FAST_RA").is_some();
    ISA.with(|cell| {
        let mut c = cell.borrow_mut();
        if !matches!(&*c, Some((a, o, f, _)) if *a == arch && *o == opt && *f == fast_ra) {
            STENCILS.with(|cache| *cache.borrow_mut() = Stencils::default());
            *c = Some((arch, opt, fast_ra, make_isa_for(arch, opt, fast_ra)));
        }
        let isa = &c.as_ref().unwrap().3;
        build(arch, fb, zero, &**isa)
    })
}

// Cranelift holds a 512-bit vector in four 128-bit parts. Return it through a caller-provided
// slot so those parts do not exceed the machine's vector return registers.
fn wide_vector_return(rets: &[Type]) -> bool {
    rets == [Type::Vec(VBits::B512)]
}

fn call_signature(params: impl Iterator<Item = ir::Type>, rets: &[Type]) -> Signature {
    let mut sig = Signature::new(CallConv::SystemV);
    if wide_vector_return(rets) {
        sig.params.push(AbiParam::special(types::I64, ArgumentPurpose::StructReturn));
    } else {
        sig.returns.extend(rets.iter().flat_map(|&t| ctys(t)).map(AbiParam::new));
    }
    sig.params.extend(params.map(AbiParam::new));
    sig
}

fn wide_result_slot(b: &mut CBuilder<'_>, args: &mut Vec<ir::Value>, rets: &[Type]) -> Option<ir::Value> {
    if !wide_vector_return(rets) {
        return None;
    }
    let slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 64, 4));
    let addr = b.ins().stack_addr(types::I64, slot, 0);
    args.insert(0, addr);
    Some(addr)
}

fn call_results(b: &mut CBuilder<'_>, call: ir::Inst, wide_result: Option<ir::Value>) -> Vec<ir::Value> {
    match wide_result {
        Some(addr) => (0..4).map(|i| b.ins().load(PART, MemFlagsData::trusted(), addr, 16 * i)).collect(),
        None => b.inst_results(call).to_vec(),
    }
}

/// Assign external symbols dense IDs in first-use order. Most functions
/// need only a few. Large literal arrays can have thousands of distinct
/// symbols, so switch to indexed lookup once linear search becomes costly.
#[derive(Default)]
struct ExternalNames<'a> {
    entries: Vec<Cow<'a, str>>,
    ids: FMap<Cow<'a, str>, u32>,
}

impl<'a> ExternalNames<'a> {
    fn intern(&mut self, name: Cow<'a, str>) -> u32 {
        let id = self.entries.len() as u32;
        if id < 32 {
            if let Some(i) = self.entries.iter().position(|n| n == &name) {
                return i as u32;
            }
        } else {
            if self.ids.is_empty() {
                self.ids.extend(self.entries.iter().cloned().enumerate().map(|(i, n)| (n, i as u32)));
            }
            if let Some(&i) = self.ids.get(&name) {
                return i;
            }
            self.ids.insert(name.clone(), id);
        }
        self.entries.push(name);
        id
    }
}

fn build(arch: Arch, fb: &FunctionBuilder, zero: &[StackSlot], isa: &dyn cranelift_codegen::isa::TargetIsa) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    let sig = call_signature(fb.params.iter().flat_map(|&t| ctys(t)), &fb.rets);
    // (FMA instructions: the target's (cranelift_native's) flag; every AArch64 core has them)
    let has_fma = arch == Arch::Aarch64 || isa.isa_flags().iter().any(|f| f.name == "has_fma" && f.as_bool() == Some(true));
    let mut func = ir::Function::with_name_signature(UserFuncName::user(0, 0), sig);
    // (Context and FunctionBuilderContext are reused across fns: the Vecs inside are not rebuilt each time)
    let (mut ctx, mut fctx) = CTXS.with(|c| c.borrow_mut().take()).unwrap_or_else(|| (Context::new(), FunctionBuilderContext::new()));
    let mut b = CBuilder::new(&mut func, &mut fctx);
    // (Name table: relocation number → name)
    let mut names = ExternalNames::default();
    let mut vals: FMap<u32, ir::Value> = FMap::default();
    // (a vector held in several parts: its parts after the first, which is in vals; its variables)
    let mut more: FMap<u32, Vec<ir::Value>> = FMap::default();
    let mut gvp: FMap<u32, Vec<Variable>> = FMap::default();
    let mut varsp: FMap<u32, Vec<Variable>> = FMap::default();
    let mut blocks: FMap<u32, ir::Block> = FMap::default();
    let mut vars: FMap<u32, Variable> = FMap::default();
    let mut slots: FMap<u32, ir::StackSlot> = FMap::default();
    // (minclif fn number → name. A Cranelift FuncRef is made per signature used at a call)
    let mut fnames: FMap<u32, &str> = FMap::default();
    let mut frefs: FMap<(&str, Vec<ir::Type>, Vec<ir::Type>, bool), ir::FuncRef> = FMap::default();
    let mut gvs: FMap<&str, ir::GlobalValue> = FMap::default();
    // Entry: the argument values (minclif values 0..) and the slots to zero. Jumps to the first block
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let ps = b.block_params(entry).to_vec();
    let ret_place = if wide_vector_return(&fb.rets) { Some(ps[0]) } else { None };
    let mut at = usize::from(ret_place.is_some());
    for (i, &t) in fb.params.iter().enumerate() {
        let n = nparts(t);
        vals.insert(i as u32, ps[at]);
        if n > 1 {
            more.insert(i as u32, ps[at + 1..at + n].to_vec());
        }
        at += n;
    }
    // Values used in a different segment (a range where a block was written contiguously) from their definition become Variables: acg sometimes uses values in blocks
    // they do not dominate (minclif keeps values in slots, so this is no problem). cranelift_frontend builds the SSA
    let mut gvars: FMap<u32, Variable> = FMap::default();
    // Slot addresses are rebuilt where they are used (not made long-lived values / Variables across segments: register allocation gets lighter)
    let remat = std::env::var_os("ZUSTC_CLIF_NO_REMAT").is_none();
    let fold_br = std::env::var_os("ZUSTC_CLIF_NO_FOLD_BR").is_none();
    let mut saddr: FMap<u32, (u32, i32)> = FMap::default();
    if remat {
        for (i, op) in fb.ops.iter().enumerate() {
            if let Op::StackAddr(sl, off) = op {
                saddr.insert(fb.res[i][0], (sl.0, *off));
            }
        }
    }
    if let Some(tr) = fb.track() {
        let segs = &tr.segs;
        let seg_of = |op: u32| -> usize {
            let (mut lo, mut hi) = (0usize, segs.len());
            while lo + 1 < hi {
                let m = (lo + hi) / 2;
                if segs[m].start <= op {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            lo
        };
        let mut first: FMap<u32, usize> = FMap::default();
        let mut multi: FSet<u32> = FSet::default();
        for &(id, op, _) in &tr.ev {
            if id >= 1 << 28 || id < fb.params.len() as u32 || saddr.contains_key(&id) {
                continue;
            }
            let sg = seg_of(op);
            match first.get(&id) {
                None => {
                    first.insert(id, sg);
                }
                Some(&f) if f != sg => {
                    multi.insert(id);
                }
                _ => {}
            }
        }
        let mut ids: Vec<u32> = multi.into_iter().collect();
        ids.sort_unstable();
        for id in ids {
            let t = fb.value_type(minclif::Value(id));
            if nparts(t) > 1 {
                let vs: Vec<Variable> = ctys(t).into_iter().map(|ct| b.declare_var(ct)).collect();
                gvp.insert(id, vs);
                continue;
            }
            let var = b.declare_var(ty(t));
            gvars.insert(id, var);
        }
    }
    // Turn stack slot fields into Variables (SROA: the same decision as minclif; slots whose address is used only by load /
    // store). Cranelift does not make stack slots SSA, so struct values no longer round-trip through memory
    let mut facc: FMap<u32, Variable> = FMap::default();
    // (slots whose every access became a Variable: not made, unless an address of one is used after all (made then,
    // by its CreateStackSlot))
    let mut promoted: Vec<bool> = vec![];
    if let (Some(tr), true) = (fb.track(), std::env::var_os("ZUSTC_CLIF_NO_SROA").is_none()) {
        let zs: Vec<u32> = zero.iter().map(|z| z.0).collect();
        let (prom, fields, ftys) = minclif::sroa(tr, fb.n_values(), fb.paddr(), fb.n_slots(), &zs);
        if !fields.is_empty() {
            let fv: Vec<Variable> = ftys
                .iter()
                .map(|&t| {
                    let var = b.declare_var(ty(t));
                    // (0 at the entry: paths that read before writing also get a definite value)
                    let z = match t {
                        Type::F64 => b.ins().f64const(0.0),
                        Type::F32 => b.ins().f32const(0.0),
                        t => b.ins().iconst(ty(t), 0),
                    };
                    b.def_var(var, z);
                    var
                })
                .collect();
            for &(op, sl, off, _, _) in &tr.acc {
                if prom[sl as usize] {
                    if let Some(&f) = fields.get(&(sl, off)) {
                        facc.insert(op, fv[f as usize]);
                    }
                }
            }
        }
        if remat {
            promoted = prom;
        }
    }
    // (Block params: those made Variables are def_var'd at the start of the block)
    let mut bparams: FMap<u32, Vec<u32>> = FMap::default();
    let mut started: FSet<u32> = FSet::default();
    let mut in_entry = true;
    // The number of predecessor blocks (jumps into it not yet written). A block that reaches 0 is sealed at once: a variable's value can be decided from the predecessors
    // on the spot, so fewer block params are placed provisionally, and branches on constant conditions can be folded
    let early_seal = std::env::var_os("ZUSTC_CLIF_LATE_SEAL").is_none();
    let mut rem: FMap<u32, u32> = FMap::default();
    if early_seal {
        b.seal_block(entry);
        let mut first = true;
        for op in &fb.ops {
            match op {
                Op::Jump(bk, _) => *rem.entry(bk.0).or_default() += 1,
                Op::Brif(_, t, _, f, _) => {
                    *rem.entry(t.0).or_default() += 1;
                    *rem.entry(f.0).or_default() += 1;
                }
                Op::SwitchToBlock(bk) if first => {
                    // (The jump from the entry)
                    *rem.entry(bk.0).or_default() += 1;
                    first = false;
                }
                _ => {}
            }
        }
    }
    let mut sealed: FSet<u32> = FSet::default();
    macro_rules! edge {
        ($bk:expr) => {
            if early_seal {
                if let Some(r) = rem.get_mut(&$bk) {
                    *r -= 1;
                    if *r == 0 && sealed.insert($bk) {
                        b.seal_block(blocks[&$bk]);
                    }
                }
            }
        };
    }
    macro_rules! v {
        ($x:expr) => {
            match gvars.get(&$x.0) {
                Some(&var) => b.use_var(var),
                None => match saddr.get(&$x.0) {
                    Some(&(sl, off)) => {
                        let ss = match slots.get(&sl) {
                            Some(&ss) => ss,
                            None => {
                                let (size, align) = fb
                                    .ops
                                    .iter()
                                    .zip(&fb.res)
                                    .find_map(|(op, r)| match op {
                                        Op::CreateStackSlot(size, align) if r.first() == Some(&sl) => Some((*size, *align)),
                                        _ => None,
                                    })
                                    .ok_or_else(|| format!("clif_backend: unknown stack slot {sl}"))?;
                                let ss = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size.max(1), align.max(1).trailing_zeros() as u8));
                                slots.insert(sl, ss);
                                ss
                            }
                        };
                        b.ins().stack_addr(types::I64, ss, off)
                    }
                    None => *vals.get(&$x.0).ok_or_else(|| format!("clif_backend: unknown value v{}", $x.0))?,
                },
            }
        };
    }
    // (a value as its parts: one for a scalar or a 128-bit vector)
    macro_rules! vp {
        ($x:expr) => {{
            let id = $x.0;
            match gvp.get(&id) {
                Some(vs) => vs.clone().into_iter().map(|var| b.use_var(var)).collect::<Vec<ir::Value>>(),
                None => {
                    let mut o = vec![v!($x)];
                    if let Some(m) = more.get(&id) {
                        o.extend_from_slice(m);
                    }
                    o
                }
            }
        }};
    }
    // (values, a vector's parts in a row: arguments of jumps, calls and returns)
    macro_rules! vsf {
        ($xs:expr) => {{
            let mut out: Vec<ir::Value> = vec![];
            for x in $xs.iter() {
                let ps = vp!(x);
                out.extend(ps);
            }
            out
        }};
    }
    let mut literals = fb.literal_ops.iter().enumerate().peekable();
    for (i, op) in fb.ops.iter().enumerate() {
        let res = &fb.res[i];
        // (Instructions that make values: values made Variables are def_var'd here)
        let makes_values = !matches!(
            op,
            Op::CreateBlock | Op::AppendBlockParam(..) | Op::SwitchToBlock(_) | Op::DeclareVar(_) | Op::CreateStackSlot(..) | Op::ImportFunction(_)
        );
        let set1 = |vals: &mut FMap<u32, ir::Value>, v: ir::Value| {
            vals.insert(res[0], v);
        };
        // (a result as its parts)
        let setp = |vals: &mut FMap<u32, ir::Value>, more: &mut FMap<u32, Vec<ir::Value>>, id: u32, ps: &[ir::Value]| {
            vals.insert(id, ps[0]);
            if ps.len() > 1 {
                more.insert(id, ps[1..].to_vec());
            }
        };
        match op {
            Op::CreateBlock => {
                let bl = b.create_block();
                blocks.insert(res[0], bl);
            }
            Op::AppendBlockParam(bk, t) => {
                let bl = blocks[&bk.0];
                let ps: Vec<ir::Value> = ctys(*t).into_iter().map(|ct| b.append_block_param(bl, ct)).collect();
                setp(&mut vals, &mut more, res[0], &ps);
                bparams.entry(bk.0).or_default().push(res[0]);
            }
            Op::SwitchToBlock(bk) => {
                let bl = blocks[&bk.0];
                if in_entry {
                    b.ins().jump(bl, &[]);
                    in_entry = false;
                    edge!(bk.0);
                }
                b.switch_to_block(bl);
                if early_seal && rem.get(&bk.0).copied().unwrap_or(0) == 0 && sealed.insert(bk.0) {
                    b.seal_block(bl);
                }
                if started.insert(bk.0) {
                    for id in bparams.get(&bk.0).cloned().unwrap_or_default() {
                        if let Some(&var) = gvars.get(&id) {
                            b.def_var(var, vals[&id]);
                        }
                        if let Some(vs) = gvp.get(&id) {
                            let mut ps = vec![vals[&id]];
                            ps.extend(more.get(&id).cloned().unwrap_or_default());
                            for (var, p) in vs.iter().zip(ps) {
                                b.def_var(*var, p);
                            }
                        }
                    }
                }
            }
            Op::DeclareVar(t) if nparts(*t) > 1 => {
                let vs: Vec<Variable> = ctys(*t).into_iter().map(|ct| b.declare_var(ct)).collect();
                varsp.insert(res[0], vs);
            }
            Op::DeclareVar(t) => {
                let var = b.declare_var(ty(*t));
                vars.insert(res[0], var);
            }
            Op::DefVar(var, x) if varsp.contains_key(&var.0) => {
                let ps = vp!(x);
                for (k, p) in ps.into_iter().enumerate() {
                    b.def_var(varsp[&var.0][k], p);
                }
            }
            Op::DefVar(var, x) => {
                let x = v!(x);
                b.def_var(vars[&var.0], x);
            }
            Op::UseVar(var) if varsp.contains_key(&var.0) => {
                let ps: Vec<ir::Value> = varsp[&var.0].clone().into_iter().map(|v| b.use_var(v)).collect();
                setp(&mut vals, &mut more, res[0], &ps);
            }
            Op::UseVar(var) => {
                let x = b.use_var(vars[&var.0]);
                set1(&mut vals, x);
            }
            Op::CreateStackSlot(..) if promoted.get(res[0] as usize).copied().unwrap_or(false) => {}
            Op::CreateStackSlot(size, align) => {
                let ss = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, (*size).max(1), (*align).max(1).trailing_zeros() as u8));
                slots.insert(res[0], ss);
            }
            Op::ImportFunction(n) => {
                fnames.insert(res[0], n);
            }
            Op::Iconst(t, x) => {
                let x = if let Some(&(index, &(at, line, _))) = literals.peek() && at == i
                    && arch == Arch::X86_64 && isa.flags().opt_level() == settings::OptLevel::None && matches!(*t, Type::I8 | Type::I16 | Type::I32 | Type::I64)
                    && ((0..=99).contains(x) || line == 0 && (0..=i32::MAX as i64).contains(x))
                {
                    // Keep the value opaque to folding and register allocation.
                    // User namespace 1 has no external symbols. Its relocations
                    // are resolved into register immediates immediately below.
                    literals.next();
                    let nm = b.func.declare_imported_user_function(UserExternalName::new(1, index as u32));
                    let g = b.create_global_value(ir::GlobalValueData::Symbol {
                        name: ExternalName::user(nm), offset: ir::immediates::Imm64::new(0), colocated: false, tls: false,
                    });
                    let value = b.ins().symbol_value(types::I64, g);
                    if *t == Type::I64 { value } else { b.ins().ireduce(ty(*t), value) }
                } else if *t == Type::I128 {
                    let lo = b.ins().iconst(types::I64, *x);
                    let hi = b.ins().iconst(types::I64, if *x < 0 { -1 } else { 0 });
                    b.ins().iconcat(lo, hi)
                } else {
                    b.ins().iconst(ty(*t), *x)
                };
                set1(&mut vals, x);
            }
            Op::Iadd(x, y) | Op::Iadd128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().iadd(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Isub(x, y) | Op::Isub128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().isub(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Imul(x, y) | Op::Imul128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().imul(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Band(x, y) | Op::Band128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().band(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Bor(x, y) | Op::Bor128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().bor(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Bxor(x, y) | Op::Bxor128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().bxor(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::IaddImm(x, k) => {
                let _t0 = v!(x);
                let r = b.ins().iadd_imm_s(_t0, *k);
                set1(&mut vals, r);
            }
            Op::Udiv(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().udiv(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Sdiv(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().sdiv(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Urem(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().urem(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Srem(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().srem(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Ishl(x, y) | Op::Ishl128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().ishl(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Ushr(x, y) | Op::Ushr128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().ushr(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Sshr(x, y) | Op::Sshr128(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().sshr(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Ineg(x) => {
                let _t0 = v!(x);
                let r = b.ins().ineg(_t0);
                set1(&mut vals, r);
            }
            Op::Bnot(x) => {
                let _t0 = v!(x);
                let r = b.ins().bnot(_t0);
                set1(&mut vals, r);
            }
            Op::Icmp(c, x, y) | Op::Icmp128(c, x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().icmp(icc(*c), _t0, _t1);
                set1(&mut vals, r);
            }
            Op::IcmpImm(c, x, k) => {
                let _t0 = v!(x);
                let r = b.ins().icmp_imm_s(icc(*c), _t0, *k);
                set1(&mut vals, r);
            }
            Op::Select(c, x, y) if nparts(fb.value_type(*x)) > 1 => {
                let cv = v!(c);
                let (xs, ys) = (vp!(x), vp!(y));
                let ps: Vec<ir::Value> = xs.into_iter().zip(ys).map(|(p, q)| b.ins().select(cv, p, q)).collect();
                setp(&mut vals, &mut more, res[0], &ps);
            }
            Op::Select(c, x, y) => {
                let _t0 = v!(c);
                let _t1 = v!(x);
                let _t2 = v!(y);
                let r = b.ins().select(_t0, _t1, _t2);
                set1(&mut vals, r);
            }
            Op::Uextend(t, x) | Op::Sextend(t, x) | Op::Ireduce(t, x) => {
                let xv = v!(x);
                let from = b.func.dfg.value_type(xv);
                let to = ty(*t);
                let r = if from == to {
                    xv
                } else if from.bits() > to.bits() {
                    b.ins().ireduce(to, xv)
                } else if matches!(op, Op::Sextend(..)) {
                    b.ins().sextend(to, xv)
                } else {
                    b.ins().uextend(to, xv)
                };
                set1(&mut vals, r);
            }
            Op::Extend128(x, signed) => {
                let _t0 = v!(x);
                let _t1 = v!(x);
                let r = if *signed { b.ins().sextend(types::I128, _t0) } else { b.ins().uextend(types::I128, _t1) };
                set1(&mut vals, r);
            }
            Op::Reduce128(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().ireduce(ty(*t), _t0);
                set1(&mut vals, r);
            }
            Op::Load(_, _, _) if facc.contains_key(&(i as u32)) => {
                let r = b.use_var(facc[&(i as u32)]);
                set1(&mut vals, r);
            }
            Op::Store(x, _, _) if facc.contains_key(&(i as u32)) => {
                let x = v!(x);
                b.def_var(facc[&(i as u32)], x);
            }
            // (a vector: its parts, at 16-byte steps; vector accesses are not known to be aligned)
            Op::Load(Type::Vec(w), a, off) => {
                let av = v!(a);
                let ps: Vec<ir::Value> = (0..w.bits() / 128).map(|k| b.ins().load(PART, simd::vflags(), av, *off + 16 * k as i32)).collect();
                setp(&mut vals, &mut more, res[0], &ps);
            }
            Op::Store(x, a, off) if matches!(fb.value_type(*x), Type::Vec(_)) => {
                let ps = vp!(x);
                let av = v!(a);
                for (k, p) in ps.into_iter().enumerate() {
                    b.ins().store(simd::vflags(), p, av, *off + 16 * k as i32);
                }
            }
            Op::Load(t, a, off) => {
                let _t0 = v!(a);
                let r = b.ins().load(ty(*t), MemFlagsData::trusted(), _t0, *off);
                set1(&mut vals, r);
            }
            Op::Store(x, a, off) => {
                let _t0 = v!(x);
                let _t1 = v!(a);
                b.ins().store(MemFlagsData::trusted(), _t0, _t1, *off);
            }
            Op::StackAddr(..) if remat => {}
            Op::StackAddr(s, off) => {
                let r = b.ins().stack_addr(types::I64, slots[&s.0], *off);
                set1(&mut vals, r);
            }
            Op::Jump(bk, args) => {
                let a: Vec<ir::BlockArg> = vsf!(args).into_iter().map(|x| x.into()).collect();
                b.ins().jump(blocks[&bk.0], &a);
                edge!(bk.0);
            }
            Op::Brif(c, tb, ta, eb, ea) => {
                let cv = v!(c);
                let ta: Vec<ir::BlockArg> = vsf!(ta).into_iter().map(|x| x.into()).collect();
                let ea: Vec<ir::BlockArg> = vsf!(ea).into_iter().map(|x| x.into()).collect();
                // (If the condition is a constant (a drop flag after a move, etc.), jump to the side taken: the other side becomes unreachable and disappears)
                let k = match b.func.dfg.value_def(b.func.dfg.resolve_aliases(cv)) {
                    ir::ValueDef::Result(inst, _) => match b.func.dfg.insts[inst] {
                        ir::InstructionData::UnaryImm { opcode: ir::Opcode::Iconst, imm } if fold_br => Some(imm.bits() != 0),
                        _ => None,
                    },
                    _ => None,
                };
                match k {
                    Some(true) => {
                        b.ins().jump(blocks[&tb.0], &ta);
                    }
                    Some(false) => {
                        b.ins().jump(blocks[&eb.0], &ea);
                    }
                    None => {
                        b.ins().brif(cv, blocks[&tb.0], &ta, blocks[&eb.0], &ea);
                    }
                }
                edge!(tb.0);
                edge!(eb.0);
            }
            Op::Return_(rs) => {
                let r: Vec<ir::Value> = vsf!(rs);
                if let Some(addr) = ret_place {
                    for (i, part) in r.into_iter().enumerate() {
                        b.ins().store(MemFlagsData::trusted(), part, addr, 16 * i as i32);
                    }
                    b.ins().return_(&[]);
                } else {
                    b.ins().return_(&r);
                }
            }
            Op::Trap => {
                b.ins().trap(TrapCode::unwrap_user(1));
            }
            Op::AtomicLoad(t, a) => {
                let _t0 = v!(a);
                let r = b.ins().atomic_load(ty(*t), MemFlagsData::trusted(), _t0);
                set1(&mut vals, r);
            }
            Op::AtomicStore(x, a) => {
                let _t0 = v!(x);
                let _t1 = v!(a);
                b.ins().atomic_store(MemFlagsData::trusted(), _t0, _t1);
            }
            Op::AtomicRmw(op, a, x) => {
                let _t0 = v!(a);
                let _t1 = v!(x);
                let o = match op {
                    minclif::AtomicOp::Xchg => ir::AtomicRmwOp::Xchg,
                    minclif::AtomicOp::Add => ir::AtomicRmwOp::Add,
                };
                let r = b.ins().atomic_rmw(ty(fb.value_type(*x)), MemFlagsData::trusted(), o, _t0, _t1);
                set1(&mut vals, r);
            }
            Op::AtomicCas(a, e, x) => {
                let _t0 = v!(a);
                let _t1 = v!(e);
                let _t2 = v!(x);
                let r = b.ins().atomic_cas(MemFlagsData::trusted(), _t0, _t1, _t2);
                set1(&mut vals, r);
            }
            Op::AtomicNot(t, a) => {
                let addr = v!(a);
                let all_bits = b.ins().iconst(ty(*t), -1);
                b.ins().atomic_rmw(ty(*t), MemFlagsData::new(), ir::AtomicRmwOp::Xor, addr, all_bits);
            }
            Op::Fence => {
                b.ins().fence();
            }
            Op::TrapCode(c) => {
                b.ins().trap(TrapCode::unwrap_user(*c));
            }
            Op::Trapz(c) => {
                let _t0 = v!(c);
                b.ins().trapz(_t0, TrapCode::unwrap_user(1));
            }
            Op::Trapnz(c) => {
                let _t0 = v!(c);
                b.ins().trapnz(_t0, TrapCode::unwrap_user(1));
            }
            Op::TrapzCode(c, k) => {
                let _t0 = v!(c);
                b.ins().trapz(_t0, TrapCode::unwrap_user(*k));
            }
            Op::TrapnzCode(c, k) => {
                let _t0 = v!(c);
                b.ins().trapnz(_t0, TrapCode::unwrap_user(*k));
            }
            Op::Call(f, args, rets) => {
                let mut av: Vec<ir::Value> = vsf!(args);
                let pt: Vec<ir::Type> = av.iter().map(|&x| b.func.dfg.value_type(x)).collect();
                let n = fnames.get(&f.0).copied().unwrap_or_default();
                let rt: Vec<ir::Type> = rets.iter().flat_map(|&t| ctys(t)).collect();
                let key = (n, pt.clone(), rt, wide_vector_return(rets));
                let fr = match frefs.get(&key) {
                    Some(&fr) => fr,
                    None => {
                        let s = call_signature(pt.into_iter(), rets);
                        let sr = b.import_signature(s);
                        // (a variadic C fn (its name marked \u{2}) reads al as the number of xmm registers passed
                        // (minclif sets it). Cranelift has no way to set al, so the call goes to a trampoline after
                        // the fn's code (`mov al, 8; jmp n`) that the relocations below point it at)
                        // (every call is a direct one, `call rel32` with a PLT32 relocation: the linker binds it to the
                        // fn of the program, or to a PLT entry for one of a shared library (libc). Not a load of the
                        // address from the GOT and an indirect call, which each call of the program paid: fib 1.3x, a
                        // matmul's inner calls 1.7x slower)
                        let idx = names.intern(Cow::Borrowed(n));
                        let nm = b.func.declare_imported_user_function(UserExternalName::new(0, idx));
                        let fr = b.import_function(ExtFuncData { name: ExternalName::user(nm), signature: sr, colocated: true, patchable: false });
                        frefs.insert(key, fr);
                        fr
                    }
                };
                let wide_result = wide_result_slot(&mut b, &mut av, rets);
                let inst = b.ins().call(fr, &av);
                let rs = call_results(&mut b, inst, wide_result);
                let mut at = 0;
                for (k, &t) in rets.iter().enumerate() {
                    let n = nparts(t);
                    if let Some(&id) = res.get(k) {
                        setp(&mut vals, &mut more, id, &rs[at..at + n]);
                    }
                    at += n;
                }
            }
            Op::CallIndirect(p, args, rets) => {
                let mut av: Vec<ir::Value> = vsf!(args);
                let s = call_signature(av.iter().map(|&x| b.func.dfg.value_type(x)), rets);
                let sr = b.import_signature(s);
                let pv = v!(p);
                let wide_result = wide_result_slot(&mut b, &mut av, rets);
                let inst = b.ins().call_indirect(sr, pv, &av);
                let rs = call_results(&mut b, inst, wide_result);
                let mut at = 0;
                for (k, &t) in rets.iter().enumerate() {
                    let n = nparts(t);
                    if let Some(&id) = res.get(k) {
                        setp(&mut vals, &mut more, id, &rs[at..at + n]);
                    }
                    at += n;
                }
            }
            Op::Vconst(x) => {
                let r = simd::vconst(&mut b, *x);
                set1(&mut vals, r);
            }
            Op::Simd(sh, o, args) => {
                let mut xs: Vec<Vec<ir::Value>> = vec![];
                for x in args {
                    let ps = vp!(x);
                    xs.push(ps);
                }
                let ps = match o {
                    minclif::VOp::X86HalfToFloat | minclif::VOp::X86FloatToHalf(_) => {
                        if arch != Arch::X86_64 {
                            return Err("F16C conversions require an x86-64 target".into());
                        }
                        let width = sh.bits.bits();
                        let name = match o {
                            minclif::VOp::X86HalfToFloat => format!("\u{3}f16c:{width}:extend"),
                            minclif::VOp::X86FloatToHalf(mode) => format!("\u{3}f16c:{width}:{mode}"),
                            _ => unreachable!(),
                        };
                        let idx = names.intern(Cow::Owned(name));
                        let nm = b.func.declare_imported_user_function(UserExternalName::new(0, idx));
                        let sig = b.import_signature(call_signature([types::I64, types::I64].into_iter(), &[]));
                        let func = b.import_function(ExtFuncData { name: ExternalName::user(nm), signature: sig, colocated: true, patchable: false });
                        let input = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 16 * xs[0].len() as u32, 4));
                        let parts = nparts(o.result(*sh));
                        let output = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 16 * parts as u32, 4));
                        for (i, &value) in xs[0].iter().enumerate() {
                            b.ins().stack_store(types::I64, value, input, (16 * i) as i32);
                        }
                        let src = b.ins().stack_addr(types::I64, input, 0);
                        let dst = b.ins().stack_addr(types::I64, output, 0);
                        b.ins().call(func, &[src, dst]);
                        (0..parts).map(|i| b.ins().stack_load(types::I64, simd::PART, output, (16 * i) as i32)).collect()
                    }
                    _ => simd::lower(&mut b, *sh, *o, &xs, has_fma)?,
                };
                setp(&mut vals, &mut more, res[0], &ps);
            }
            Op::SymbolAddr(n) => {
                let gv = match gvs.get(n.as_str()) {
                    Some(&g) => g,
                    None => {
                        let idx = names.intern(Cow::Borrowed(n));
                        let nm = b.func.declare_imported_user_function(UserExternalName::new(0, idx));
                        let g = b.create_global_value(ir::GlobalValueData::Symbol {
                            name: ExternalName::user(nm),
                            offset: ir::immediates::Imm64::new(0),
                            colocated: false,
                            tls: false,
                        });
                        gvs.insert(n, g);
                        g
                    }
                };
                let r = b.ins().symbol_value(types::I64, gv);
                set1(&mut vals, r);
            }
            Op::F64const(x) => {
                let r = b.ins().f64const(*x);
                set1(&mut vals, r);
            }
            Op::F32const(x) => {
                let r = b.ins().f32const(*x);
                set1(&mut vals, r);
            }
            Op::Fadd(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fadd(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Fsub(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fsub(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Fmul(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fmul(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Fdiv(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fdiv(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Sqrt(x) => {
                let _t0 = v!(x);
                let r = b.ins().sqrt(_t0);
                set1(&mut vals, r);
            }
            Op::Floor(x) => {
                let _t0 = v!(x);
                let r = b.ins().floor(_t0);
                set1(&mut vals, r);
            }
            Op::Ceil(x) => {
                let _t0 = v!(x);
                let r = b.ins().ceil(_t0);
                set1(&mut vals, r);
            }
            Op::Trunc(x) => {
                let _t0 = v!(x);
                let r = b.ins().trunc(_t0);
                set1(&mut vals, r);
            }
            Op::Fneg(x) => {
                let _t0 = v!(x);
                let r = b.ins().fneg(_t0);
                set1(&mut vals, r);
            }
            Op::Fabs(x) => {
                let _t0 = v!(x);
                let r = b.ins().fabs(_t0);
                set1(&mut vals, r);
            }
            Op::Fcopysign(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fcopysign(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Fma(x, y, z) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let _t2 = v!(z);
                let r = b.ins().fma(_t0, _t1, _t2);
                set1(&mut vals, r);
            }
            Op::Bitcast(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().bitcast(ty(*t), MemFlagsData::new(), _t0);
                set1(&mut vals, r);
            }
            Op::Fcmp(c, x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().fcmp(fcc(*c), _t0, _t1);
                set1(&mut vals, r);
            }
            Op::Fpromote(x) => {
                let _t0 = v!(x);
                let r = b.ins().fpromote(types::F64, _t0);
                set1(&mut vals, r);
            }
            Op::Fdemote(x) => {
                let _t0 = v!(x);
                let r = b.ins().fdemote(types::F32, _t0);
                set1(&mut vals, r);
            }
            Op::FcvtFromSint(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().fcvt_from_sint(ty(*t), _t0);
                set1(&mut vals, r);
            }
            Op::FcvtFromUint(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().fcvt_from_uint(ty(*t), _t0);
                set1(&mut vals, r);
            }
            Op::FcvtToSintSat(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().fcvt_to_sint_sat(ty(*t), _t0);
                set1(&mut vals, r);
            }
            Op::FcvtToUintSat(t, x) => {
                let _t0 = v!(x);
                let r = b.ins().fcvt_to_uint_sat(ty(*t), _t0);
                set1(&mut vals, r);
            }
            Op::Iconcat(lo, hi) => {
                let _t0 = v!(lo);
                let _t1 = v!(hi);
                let r = b.ins().iconcat(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Isplit(x) => {
                let _t0 = v!(x);
                let (lo, hi) = b.ins().isplit(_t0);
                vals.insert(res[0], lo);
                vals.insert(res[1], hi);
            }
            Op::Udiv128(x, y) | Op::Sdiv128(x, y) | Op::Urem128(x, y) | Op::Srem128(x, y) => {
                // (i128 division is libgcc: same as minclif)
                let n = match op {
                    Op::Udiv128(..) => "__udivti3",
                    Op::Sdiv128(..) => "__divti3",
                    Op::Urem128(..) => "__umodti3",
                    _ => "__modti3",
                };
                let mut s = Signature::new(CallConv::SystemV);
                s.params = vec![AbiParam::new(types::I128), AbiParam::new(types::I128)];
                s.returns = vec![AbiParam::new(types::I128)];
                let sr = b.import_signature(s);
                let idx = names.intern(Cow::Borrowed(n));
                let nm = b.func.declare_imported_user_function(UserExternalName::new(0, idx));
                let fr = b.import_function(ExtFuncData { name: ExternalName::user(nm), signature: sr, colocated: false, patchable: false });
                let (xv, yv) = (v!(x), v!(y));
                let inst = b.ins().call(fr, &[xv, yv]);
                let r = b.inst_results(inst)[0];
                set1(&mut vals, r);
            }
            Op::UaddOverflow(x, y) | Op::UsubOverflow(x, y) | Op::SaddOverflow(x, y) | Op::SsubOverflow(x, y) | Op::UmulOverflow(x, y) | Op::SmulOverflow(x, y) => {
                let (xv, yv) = (v!(x), v!(y));
                let (r, o) = match op {
                    Op::UaddOverflow(..) => b.ins().uadd_overflow(xv, yv),
                    Op::UsubOverflow(..) => b.ins().usub_overflow(xv, yv),
                    Op::SaddOverflow(..) => b.ins().sadd_overflow(xv, yv),
                    Op::SsubOverflow(..) => b.ins().ssub_overflow(xv, yv),
                    Op::UmulOverflow(..) => b.ins().umul_overflow(xv, yv),
                    _ => b.ins().smul_overflow(xv, yv),
                };
                vals.insert(res[0], r);
                vals.insert(res[1], o);
            }
            Op::Umulhi(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().umulhi(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Clz(x) => {
                let _t0 = v!(x);
                let r = b.ins().clz(_t0);
                set1(&mut vals, r);
            }
            Op::Ctz(x) => {
                let _t0 = v!(x);
                let r = b.ins().ctz(_t0);
                set1(&mut vals, r);
            }
            Op::Popcnt(x) => {
                let _t0 = v!(x);
                let r = b.ins().popcnt(_t0);
                set1(&mut vals, r);
            }
            Op::Bswap(x) => {
                let _t0 = v!(x);
                let r = b.ins().bswap(_t0);
                set1(&mut vals, r);
            }
            Op::Rotl(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().rotl(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Rotr(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().rotr(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Smin(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().smin(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Umin(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().umin(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Smax(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().smax(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Umax(x, y) => {
                let _t0 = v!(x);
                let _t1 = v!(y);
                let r = b.ins().umax(_t0, _t1);
                set1(&mut vals, r);
            }
            Op::Iabs(x) => {
                let _t0 = v!(x);
                let r = b.ins().iabs(_t0);
                set1(&mut vals, r);
            }
        }
        if makes_values {
            for id in res {
                if let (Some(&var), Some(&v)) = (gvars.get(id), vals.get(id)) {
                    b.def_var(var, v);
                }
                if let (Some(vs), Some(&v)) = (gvp.get(id), vals.get(id)) {
                    let mut ps = vec![v];
                    ps.extend(more.get(id).cloned().unwrap_or_default());
                    for (var, p) in vs.clone().into_iter().zip(ps) {
                        b.def_var(var, p);
                    }
                }
            }
        }
    }
    b.seal_all_blocks();
    b.finalize(isa.frontend_config());
    // (Slots zeroed at the entry (drop flags): they are created midway, so they are written at the head of the entry after assembling)
    if !zero.is_empty() {
        use cranelift_codegen::cursor::{Cursor, FuncCursor};
        let mut pos = FuncCursor::new(&mut func).at_first_insertion_point(entry);
        for z in zero {
            if let Some(&ss) = slots.get(&z.0) {
                let k = pos.ins().iconst(types::I8, 0);
                pos.ins().stack_store(types::I64, k, ss, 0);
            }
        }
    }
    // (ZUSTC_CLIF_STATS=1: prints counts per instruction kind. ZUSTC_CLIF_DUMP=1: prints the IR)
    if std::env::var_os("ZUSTC_CLIF_STATS").is_some() {
        let mut n = 0;
        for bl in func.layout.blocks() {
            for i in func.layout.block_insts(bl) {
                n += 1;
                eprintln!("CLIFOP {}", func.dfg.insts[i].opcode());
            }
        }
        eprintln!("CLIFFN insts={n} blocks={} slots={} values={}", func.layout.blocks().count(), func.sized_stack_slots.len(), func.dfg.num_values());
    }
    if std::env::var_os("ZUSTC_CLIF_DUMP").is_some() {
        eprintln!("{}", func.display());
    }
    let stat_n = if std::env::var_os("ZUSTC_CLIF_TIME").is_some() { Some((func.dfg.num_insts(), func.layout.blocks().count(), std::time::Instant::now())) } else { None };
    ctx.func = func;
    // (-O: the mid-end, then the branches its values decide folded (known_branches), and the blocks that leaves
    // unreachable removed before lowering. Not ctx.compile, which would run the mid-end a second time)
    let folded;
    let code = if isa.flags().opt_level() != settings::OptLevel::None && std::env::var_os("ZUSTC_NO_KNOWN_BRANCHES").is_none() {
        let mut cp = ControlPlane::default();
        ctx.optimize(isa, &mut cp).map_err(|e| format!("cranelift: {e:?}"))?;
        if known_branches::fold(&mut ctx) > 0 {
            ctx.flowgraph();
            ctx.eliminate_unreachable_code(isa).map_err(|e| format!("cranelift: {e:?}"))?;
            ctx.flowgraph();
        }
        let stencil = REGALLOC.with(|ra| isa.compile_function(&ctx.func, &ctx.domtree, &mut ra.borrow_mut(), false, &mut cp)).map_err(|e| format!("cranelift: {e:?}"))?;
        folded = stencil.apply_params(&ctx.func.params);
        &folded
    } else if isa.flags().opt_level() == settings::OptLevel::None {
        folded = lower(&mut ctx, isa)?;
        &folded
    } else {
        ctx.compile(isa, &mut ControlPlane::default()).map_err(|e| format!("cranelift: {:?}", e.inner))?;
        ctx.compiled_code().unwrap()
    };
    if let Some((n, bl, t)) = stat_n {
        eprintln!("CLIFTIME {n} {bl} {}", t.elapsed().as_micros());
    }
    let mut relocs = vec![];
    let mut data = code.buffer.data().to_vec();
    // Local machine-code helpers and variadic trampolines, appended after the function.
    let mut tramps: Vec<(String, u32)> = vec![];
    for r in code.buffer.relocs() {
        let name = match r.target {
            RelocTarget::ExternalName(ExternalName::User(reff)) => {
                let n = &ctx.func.params.user_named_funcs()[reff];
                if n.namespace == 1 {
                    let offset = r.offset as usize;
                    // Relax exactly MOV r64,[RIP+disp32] to MOV r64,imm32.
                    // Both are seven bytes; flags, instruction boundaries and
                    // the destination register are unchanged. Refuse anything
                    // else and recompile the function with ordinary constants.
                    if r.kind != CReloc::X86GOTPCRel4 || r.addend != -4 || offset < 3 || offset + 4 > data.len()
                        || data[offset-3] & !4 != 0x48 || data[offset-2] != 0x8b || data[offset-1] & 0xc7 != 0x05
                    {
                        return Err("cranelift: unsupported literal relocation".into());
                    }
                    let (op, _, _) = fb.literal_ops[n.index as usize];
                    let Op::Iconst(_, value) = fb.ops[op] else { unreachable!() };
                    data[offset-3] = 0x48 | ((data[offset-3] >> 2) & 1);
                    data[offset-2] = 0xc7;
                    data[offset-1] = 0xc0 | ((data[offset-1] >> 3) & 7);
                    data[offset..offset+4].copy_from_slice(&(value as u32).to_le_bytes());
                    relocs.push(Reloc { offset: r.offset, name: String::new(), kind: minclif::LITERAL_OFFSET, addend: n.index as i64 });
                    continue;
                }
                names.entries.get(n.index as usize).map(|s| s.to_string()).unwrap_or_default()
            }
            ref t => return Err(format!("cranelift: unsupported reloc target {t:?}")),
        };
        let kind = match r.kind {
            CReloc::X86CallPLTRel4 | CReloc::X86CallPCRel4 => 4,
            CReloc::X86GOTPCRel4 => 9,
            CReloc::X86PCRel4 => 2,
            CReloc::Abs8 if arch == Arch::X86_64 => 1,
            // (AArch64's ELF types: CALL26, ADR_PREL_PG_HI21, ADD_ABS_LO12_NC, ADR_GOT_PAGE, LD64_GOT_LO12_NC, ABS64)
            CReloc::Arm64Call => 283,
            CReloc::Aarch64AdrPrelPgHi21 => 275,
            CReloc::Aarch64AddAbsLo12Nc => 277,
            CReloc::Aarch64AdrGotPage21 => 311,
            CReloc::Aarch64Ld64GotLo12Nc => 312,
            CReloc::Abs8 => 257,
            k => return Err(format!("cranelift: unsupported reloc kind {k:?}")),
        };
        // (a variadic C callee (\u{2}): x86-64's SysV wants al set, through a trampoline; AAPCS64 (Linux) passes
        // variadic arguments as named ones, so the call is a plain one)
        let name = match name.strip_prefix('\u{2}') {
            Some(callee) if arch == Arch::Aarch64 => callee.to_string(),
            _ => name,
        };
        let variadic = name.strip_prefix('\u{2}');
        let f16c = x86_f16c_thunk(&name);
        if variadic.is_some() || f16c.is_some() {
            let o = r.offset as usize;
            // (a direct call's rel32, or the address loaded from the GOT (`mov reg, [rip+X]`), made a `lea` of the
            // trampoline as a linker relaxes GOTPCRELX)
            let got_load = kind == 9 && o >= 2 && data[o - 2] == 0x8B && data[o - 1] & 0xC7 == 0x05;
            if kind != 4 && !got_load {
                return Err(format!("cranelift: unexpected reloc kind {:?} for a call through a trampoline", r.kind));
            }
            if got_load {
                data[o - 2] = 0x8D;
            }
            let at = match tramps.iter().find(|(n, _)| *n == name) {
                Some(&(_, at)) => at,
                None => {
                    let at = data.len() as u32;
                    if let Some(callee) = variadic {
                        // mov al, 8; jmp rel32
                        data.extend_from_slice(&[0xB0, 0x08, 0xE9, 0, 0, 0, 0]);
                        relocs.push(Reloc { offset: at + 3, name: callee.to_string(), kind: 4, addend: -4 });
                    } else if let Some(thunk) = f16c {
                        data.extend_from_slice(&thunk);
                    }
                    tramps.push((name, at));
                    at
                }
            };
            let rel = (at as i64 + r.addend - r.offset as i64) as i32;
            data[r.offset as usize..r.offset as usize + 4].copy_from_slice(&rel.to_le_bytes());
            continue;
        }
        relocs.push(Reloc { offset: r.offset, name, kind, addend: r.addend });
    }
    let traps: Vec<(u32, u8)> = code.buffer.traps().iter().map(|t| (t.offset, t.code.as_raw().get())).collect();
    ctx.clear();
    CTXS.with(|c| *c.borrow_mut() = Some((ctx, fctx)));
    Ok((data, relocs, traps))
}

/// F16C takes the input from rdi and stores the result through rsi. The helper preserves the hardware's
/// rounding and MXCSR behavior. Cranelift represents a 256-bit vector as two 128-bit values.
fn x86_f16c_thunk(name: &str) -> Option<Vec<u8>> {
    let (width, conversion) = name.strip_prefix("\u{3}f16c:")?.split_once(':')?;
    let wide = match width {
        "128" => false,
        "256" => true,
        _ => return None,
    };
    let vex = if wide { 0x7d } else { 0x79 };
    let mov = if wide { 0xfc } else { 0xf8 };
    let mut bytes = if conversion == "extend" {
        // vcvtph2ps (rdi), xmm0/ymm0; vmovups xmm0/ymm0, (rsi)
        vec![0xc4, 0xe2, vex, 0x13, 0x07, 0xc5, mov, 0x11, 0x06]
    } else {
        let mode: u8 = conversion.parse().ok()?;
        // vmovups (rdi), xmm0/ymm0; vcvtps2ph imm, xmm0/ymm0, xmm0; vmovups xmm0, (rsi)
        vec![0xc5, mov, 0x10, 0x07, 0xc4, 0xe3, vex, 0x1d, 0xc0, mode, 0xc5, 0xf8, 0x11, 0x06]
    };
    if wide {
        bytes.extend_from_slice(&[0xc5, 0xf8, 0x77]); // vzeroupper
    }
    bytes.push(0xc3); // ret
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_names_keep_first_use_ids_across_the_index_threshold() {
        let mut names = ExternalNames::default();
        assert_eq!(names.intern(Cow::Borrowed("first")), 0);
        for n in 1..96 {
            assert_eq!(names.intern(Cow::Owned(format!("sym{n}"))), n);
            assert_eq!(names.intern(Cow::Owned("first".to_string())), 0);
        }
        for (n, name) in [(1, "sym1"), (31, "sym31"), (32, "sym32"), (95, "sym95")] {
            assert_eq!(names.intern(Cow::Borrowed(name)), n);
            assert_eq!(names.entries[n as usize], name);
        }
        assert_eq!(names.entries.len(), 96);
    }

    #[test]
    fn editable_immediates_leave_no_symbol_and_do_not_leak_between_stencils() {
        for ty in [Type::I8, Type::I16, Type::I32, Type::I64] {
            for value in [0, 99, 7] {
                let mut fb = FunctionBuilder::new(vec![], vec![ty]);
                let block = fb.create_block();
                fb.switch_to_block(block);
                let index = fb.ops.len();
                let arg = fb.iconst(ty, value);
                fb.literal_ops.push((index, 2, 8));
                fb.return_(&[arg]);
                let (code, relocs, _) = compile(&fb, &[], false).unwrap();
                assert_eq!(relocs.len(), 1);
                let r = &relocs[0];
                assert_eq!(r.kind, minclif::LITERAL_OFFSET);
                assert_eq!(r.addend, 0);
                let at = r.offset as usize;
                assert_eq!(&code[at..at + 4], &(value as u32).to_le_bytes());
                assert!(compile(&fb, &[], true).unwrap().1.is_empty());
            }
        }
    }

    #[test]
    fn shared_stencil_resolves_each_callers_own_symbols() {
        let caller = |name: &str| {
            let mut fb = FunctionBuilder::new(vec![], vec![]);
            let block = fb.create_block();
            fb.switch_to_block(block);
            let callee = fb.import_function(name);
            fb.call(callee, &[], &[]);
            fb.return_(&[]);
            compile(&fb, &[], false).unwrap()
        };
        caller("first");
        let (before, a, _) = caller("second");
        let (after, b, _) = caller("third");
        assert_eq!(before, after);
        assert_eq!(a[0].name, "second");
        assert_eq!(b[0].name, "third");
        STENCILS.with(|cache| assert_eq!(cache.borrow().entries.len(), 1));
    }
}
