//! A thin layer that builds an API of the same shape as Cranelift's FunctionBuilder / InstBuilder on top of zust_ir::Recorder, which only records instructions
//! (making machine code is the backend's job: codegen's lower rebuilds the recording with minclif / Cranelift).
//! It is there so the code of codegen.rs (the Cranelift version) can be moved over almost as is.
//! Dispatching instructions by type (i128 / floating point) is also done here.

pub use crate::ir::{Block, FloatCC, IntCC, StackSlot, Type, Value, Variable};
use crate::ir::{FuncRef as MFuncRef, Recorder as M};

pub mod types {
    use crate::ir::Type;
    pub const I8: Type = Type::I8;
    pub const I16: Type = Type::I16;
    pub const I32: Type = Type::I32;
    pub const I64: Type = Type::I64;
    pub const I128: Type = Type::I128;
    pub const F32: Type = Type::F32;
    pub const F64: Type = Type::F64;
    pub const V128: Type = Type::Vec(crate::ir::VBits::B128);
}

/// Memory access flags (meaningless in minclif)
#[derive(Clone, Copy, Default)]
pub struct MemFlagsData;
impl MemFlagsData {
    pub fn trusted() -> Self {
        MemFlagsData
    }
    pub fn new() -> Self {
        MemFlagsData
    }
    pub fn set_notrap(&mut self) {}
}

#[derive(Clone, Copy)]
pub struct TrapCode(pub u8);
impl TrapCode {
    pub fn unwrap_user(c: u8) -> TrapCode {
        TrapCode(c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AbiParam {
    pub value_type: Type,
}
impl AbiParam {
    pub fn new(t: Type) -> AbiParam {
        AbiParam { value_type: t }
    }
    pub fn sext(self) -> AbiParam {
        self
    }
    pub fn uext(self) -> AbiParam {
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signature {
    pub params: Vec<AbiParam>,
    pub returns: Vec<AbiParam>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FuncRef(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SigRef(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Inst(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GlobalValue(pub u32);

pub struct FunctionBuilder {
    pub m: M,
    funcs: Vec<(MFuncRef, String, Vec<Type>)>,
    sigs: Vec<Vec<Type>>,
    results: Vec<Vec<Value>>,
    gvs: Vec<String>,
    /// Recorded in increasing value order, so rollback only needs to
    /// discard the suffix produced after the mark.
    consts: Vec<(u32, i64)>,
    /// The values of f32const / f64const that are a NaN (a pattern may not be one)
    nans: Vec<u32>,
    /// Jumps between blocks (the borrow checker's CFG)
    pub edges: Vec<(Block, Block)>,
    /// The current block has had a terminator placed (instructions after this are unreachable)
    pub dead: bool,
    /// A block left without a terminator → the block switched to (falls through to it unless we come back)
    pub falls: Vec<(Block, Block)>,
}

/// What a FunctionBuilder had built at a point (FunctionBuilder::mark), to come back to (FunctionBuilder::rollback)
#[derive(Clone, Debug)]
pub struct BuilderMark {
    m: crate::ir::Mark,
    funcs: usize,
    sigs: usize,
    results: usize,
    gvs: usize,
    edges: usize,
    falls: Vec<(Block, Block)>,
    dead: bool,
}

impl BuilderMark {
    /// The number of values made before the mark
    pub fn n_values(&self) -> usize {
        self.m.n_values()
    }
    /// The number of fns imported before the mark
    pub fn n_funcs(&self) -> usize {
        self.funcs
    }
}

impl FunctionBuilder {
    /// The point built up to now
    pub fn mark(&self) -> BuilderMark {
        BuilderMark {
            m: self.m.mark(),
            funcs: self.funcs.len(),
            sigs: self.sigs.len(),
            results: self.results.len(),
            gvs: self.gvs.len(),
            edges: self.edges.len(),
            falls: self.falls.clone(),
            dead: self.dead,
        }
    }

    /// Forgets what was built since the mark (Recorder::rollback), and the fns, symbols, constants and jumps recorded
    /// with it
    pub fn rollback(&mut self, mk: BuilderMark) {
        let nv = mk.m.n_values() as u32;
        self.m.rollback(mk.m);
        self.funcs.truncate(mk.funcs);
        self.sigs.truncate(mk.sigs);
        self.results.truncate(mk.results);
        self.gvs.truncate(mk.gvs);
        self.edges.truncate(mk.edges);
        self.falls = mk.falls;
        self.dead = mk.dead;
        while self.consts.last().is_some_and(|&(v, _)| v >= nv) {
            self.consts.pop();
        }
        while self.nans.last().is_some_and(|&v| v >= nv) {
            self.nans.pop();
        }
    }

    pub fn new(sig: &Signature) -> FunctionBuilder {
        let ps = sig.params.iter().map(|p| p.value_type).collect();
        let rs = sig.returns.iter().map(|p| p.value_type).collect();
        FunctionBuilder { m: M::new(ps, rs), funcs: vec![], sigs: vec![], results: vec![], gvs: vec![], consts: vec![], nans: vec![], edges: vec![], dead: false, falls: vec![] }
    }
    pub fn ins(&mut self) -> Ins<'_> {
        Ins(self)
    }
    pub fn func_params(&self) -> Vec<Value> {
        self.m.func_params()
    }
    pub fn value_type(&self, v: Value) -> Type {
        self.m.value_type(v)
    }
    /// v is the address of a stack slot (no drop frees it)
    pub fn is_stack_addr(&self, v: Value) -> bool {
        self.m.is_stack_addr(v)
    }
    pub fn create_block(&mut self) -> Block {
        self.m.create_block()
    }
    pub fn append_block_param(&mut self, b: Block, t: Type) -> Value {
        self.m.append_block_param(b, t)
    }
    pub fn block_params(&self, b: Block) -> Vec<Value> {
        self.m.block_params(b)
    }
    pub fn switch_to_block(&mut self, b: Block) {
        if let Some(c) = self.m.current_block() {
            if !self.dead && c != b {
                self.falls.push((c, b));
            }
        }
        self.falls.retain(|f| f.0 != b);
        self.dead = false;
        self.m.switch_to_block(b)
    }
    /// The block the borrow checker records into (None after a terminator)
    pub fn live_block(&self) -> Option<Block> {
        if self.dead { None } else { self.m.current_block() }
    }
    /// CFG edges (including fallthroughs)
    pub fn cfg_edges(&self) -> Vec<(Block, Block)> {
        let mut e = self.edges.clone();
        e.extend_from_slice(&self.falls);
        e
    }
    pub fn n_blocks(&self) -> usize {
        self.m.n_blocks()
    }
    pub fn current_block(&self) -> Option<Block> {
        self.m.current_block()
    }
    pub fn seal_block(&mut self, _: Block) {}
    pub fn seal_all_blocks(&mut self) {}
    pub fn set_cold_block(&mut self, _: Block) {}
    pub fn declare_var(&mut self, t: Type) -> Variable {
        self.m.declare_var(t)
    }
    pub fn def_var(&mut self, var: Variable, v: Value) {
        // (An i128 variable is 16 bytes: minclif's variables are 8 bytes, so the value is used as is)
        self.m.def_var(var, v)
    }
    pub fn use_var(&mut self, var: Variable) -> Value {
        self.m.use_var(var)
    }
    /// (size, alignment)
    pub fn create_stack_slot(&mut self, size: u32, align: u32) -> StackSlot {
        self.m.create_stack_slot(size, align)
    }
    /// Registers a fn by name and return types
    pub fn import_function(&mut self, name: &str, rets: Vec<Type>) -> FuncRef {
        if let Some(i) = self.funcs.iter().position(|f| f.1 == name && f.2 == rets) {
            return FuncRef(i as u32);
        }
        let r = self.m.import_function(name);
        self.funcs.push((r, name.to_string(), rets));
        FuncRef(self.funcs.len() as u32 - 1)
    }
    /// Without a push the thread's cleanup list is already balanced on
    /// every normal return. Preserve value numbers for all backends, and
    /// remove only restores using the function's own entry checkpoint.
    pub(super) fn remove_empty_cleanup_scope(&mut self, head: Value, restore: Option<FuncRef>) {
        use crate::ir::Op;
        let restore = restore.map(|f| self.funcs[f.0 as usize].0);
        let m = &mut self.m;
        let mut removed = Vec::new();
        let mut next = 0;
        for i in 0..m.ops.len() {
            if let Op::Call(f, args, _) = &m.ops[i] {
                if Some(*f) == restore && args.as_slice() == [head] {
                    debug_assert!(m.res[i].is_empty());
                    if !m.literals.is_empty() { removed.push(i); }
                    continue;
                }
                if m.res[i].as_slice() == [head.0] {
                    m.ops[i] = Op::Iconst(super::PTR, 0);
                }
            }
            if i != next {
                m.ops.swap(i, next);
                m.res.swap(i, next);
            }
            next += 1;
        }
        m.ops.truncate(next);
        m.res.truncate(next);
        // Integer edit sites are indexed by operation, not result.
        for (op, _, _) in &mut m.literals {
            if *op != usize::MAX {
                *op -= removed.partition_point(|&i| i < *op);
            }
        }
    }

    pub fn import_signature(&mut self, s: Signature) -> SigRef {
        self.sigs.push(s.returns.iter().map(|p| p.value_type).collect());
        SigRef(self.sigs.len() as u32 - 1)
    }
    pub fn symbol(&mut self, name: &str) -> GlobalValue {
        if let Some(i) = self.gvs.iter().position(|g| g == name) {
            return GlobalValue(i as u32);
        }
        self.gvs.push(name.to_string());
        GlobalValue(self.gvs.len() as u32 - 1)
    }
    /// A relocatable operand must never suppress an arithmetic check.
    pub fn editable_operand(&mut self, v: Value) {
        if let Ok(i) = self.consts.binary_search_by_key(&v.0, |&(id, _)| id) {
            self.consts.remove(i);
        }
    }

    /// The constant, if the value is the result of an iconst
    pub fn iconst_value(&self, v: Value) -> Option<i64> {
        self.consts.binary_search_by_key(&v.0, |&(id, _)| id).ok().map(|i| self.consts[i].1)
    }
    /// Whether the value is an f32const / f64const of a NaN
    pub fn is_nan_const(&self, v: Value) -> bool {
        self.nans.contains(&v.0)
    }
    pub fn inst_results(&self, i: Inst) -> &[Value] {
        &self.results[i.0 as usize]
    }
    pub fn set_zero(&mut self, z: &[StackSlot]) {
        self.m.set_zero(z)
    }
    fn push_results(&mut self, v: Vec<Value>) -> Inst {
        self.results.push(v);
        Inst(self.results.len() as u32 - 1)
    }
}

/// Assembling one instruction (as in Cranelift, made with `b.ins()` on each use)
pub struct Ins<'a>(&'a mut FunctionBuilder);

fn is128(b: &M, v: Value) -> bool {
    b.value_type(v) == Type::I128
}

impl Ins<'_> {
    fn m(&mut self) -> &mut M {
        &mut self.0.m
    }
    pub fn iconst(self, t: Type, x: i64) -> Value {
        let m = &mut self.0.m;
        // (a vector of zeros, for a default value: a 128-bit constant, or a splat of a wider vector)
        if let Type::Vec(w) = t {
            if w == crate::ir::VBits::B128 {
                return m.vconst(x as u64 as u128);
            }
            let z = m.iconst(Type::I64, x);
            return m.simd(crate::ir::Shape::new(crate::ir::Lane::I64, w), crate::ir::VOp::Splat, &[z]);
        }
        if t == Type::I128 {
            let lo = m.iconst(Type::I64, x);
            let hi = m.iconst(Type::I64, 0);
            return m.iconcat(lo, hi);
        }
        // (Truncate to the width: kept zero-extended)
        let x = match t {
            Type::I8 => x as u8 as i64,
            Type::I16 => x as u16 as i64,
            Type::I32 => x as u32 as i64,
            _ => x,
        };
        let v = m.iconst(t, x);
        self.0.consts.push((v.0, x));
        v
    }
    pub fn f64const(mut self, x: f64) -> Value {
        let v = self.m().f64const(x);
        if x.is_nan() {
            self.0.nans.push(v.0);
        }
        v
    }
    pub fn f32const(mut self, x: f32) -> Value {
        let v = self.m().f32const(x);
        if x.is_nan() {
            self.0.nans.push(v.0);
        }
        v
    }
    pub fn load(mut self, t: Type, _: MemFlagsData, a: Value, off: i32) -> Value {
        self.m().load(t, a, off)
    }
    pub fn store(mut self, _: MemFlagsData, v: Value, a: Value, off: i32) {
        self.m().store(v, a, off)
    }
    pub fn stack_addr(mut self, _: Type, s: StackSlot, off: i32) -> Value {
        self.m().stack_addr(s, off)
    }
    pub fn stack_load(mut self, t: Type, s: StackSlot, off: i32) -> Value {
        let m = self.m();
        let a = m.stack_addr(s, 0);
        m.load(t, a, off)
    }
    pub fn stack_store(mut self, v: Value, s: StackSlot, off: i32) {
        let m = self.m();
        let a = m.stack_addr(s, 0);
        m.store(v, a, off)
    }
    pub fn jump(mut self, b: Block, args: &[Value]) {
        if let Some(c) = self.0.live_block() {
            self.0.edges.push((c, b));
        }
        self.0.dead = true;
        self.m().jump(b, args)
    }
    pub fn brif(mut self, c: Value, a: Block, aa: &[Value], b: Block, ba: &[Value]) {
        if let Some(cur) = self.0.live_block() {
            // (both edges, a constant condition's too: the borrow check, as rustc's, does not fold `false || ..`)
            self.0.edges.push((cur, a));
            self.0.edges.push((cur, b));
        }
        self.0.dead = true;
        self.m().brif(c, a, aa, b, ba)
    }
    pub fn return_(mut self, vs: &[Value]) {
        self.0.dead = true;
        self.m().return_(vs)
    }
    pub fn trap(mut self, c: TrapCode) {
        self.0.dead = true;
        self.m().trap_code(c.0)
    }
    pub fn trapz(mut self, v: Value, c: TrapCode) {
        self.m().trapz_code(v, c.0)
    }
    pub fn trapnz(mut self, v: Value, c: TrapCode) {
        self.m().trapnz_code(v, c.0)
    }
    pub fn call(self, f: FuncRef, args: &[Value]) -> Inst {
        let (r, _, rets) = self.0.funcs[f.0 as usize].clone();
        let out = self.0.m.call(r, args, &rets);
        self.0.push_results(out)
    }
    pub fn call_indirect(self, s: SigRef, p: Value, args: &[Value]) -> Inst {
        let rets = self.0.sigs[s.0 as usize].clone();
        let out = self.0.m.call_indirect(p, args, &rets);
        self.0.push_results(out)
    }
    pub fn symbol_value(self, _: Type, g: GlobalValue) -> Value {
        let n = self.0.gvs[g.0 as usize].clone();
        self.0.m.symbol_addr(&n)
    }
    pub fn func_addr(self, _: Type, f: FuncRef) -> Value {
        let n = self.0.funcs[f.0 as usize].1.clone();
        self.0.m.symbol_addr(&n)
    }

    // --- Integers ---------------------------------------------------------
    pub fn iadd(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.iadd128(a, b) } else if m.value_type(a).is_float() { m.fadd(a, b) } else { m.iadd(a, b) }
    }
    pub fn isub(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.isub128(a, b) } else { m.isub(a, b) }
    }
    pub fn imul(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.imul128(a, b) } else { m.imul(a, b) }
    }
    pub fn udiv(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.udiv128(a, b) } else { m.udiv(a, b) }
    }
    pub fn sdiv(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.sdiv128(a, b) } else { m.sdiv(a, b) }
    }
    pub fn urem(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.urem128(a, b) } else { m.urem(a, b) }
    }
    pub fn srem(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.srem128(a, b) } else { m.srem(a, b) }
    }
    pub fn band(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.band128(a, b) } else { m.band(a, b) }
    }
    pub fn bor(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.bor128(a, b) } else { m.bor(a, b) }
    }
    pub fn bxor(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.bxor128(a, b) } else { m.bxor(a, b) }
    }
    pub fn ishl(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let b = if is128(m, b) { m.reduce128(Type::I64, b) } else { b };
            m.ishl128(a, b)
        } else {
            let b = if is128(m, b) { m.reduce128(Type::I64, b) } else { b };
            m.ishl(a, b)
        }
    }
    pub fn ushr(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        let b = if is128(m, b) { m.reduce128(Type::I64, b) } else { b };
        if is128(m, a) { m.ushr128(a, b) } else { m.ushr(a, b) }
    }
    pub fn sshr(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        let b = if is128(m, b) { m.reduce128(Type::I64, b) } else { b };
        if is128(m, a) { m.sshr128(a, b) } else { m.sshr(a, b) }
    }
    pub fn rotl(mut self, a: Value, b: Value) -> Value {
        self.m().rotl(a, b)
    }
    pub fn rotr(mut self, a: Value, b: Value) -> Value {
        self.m().rotr(a, b)
    }
    pub fn ineg(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let lo = m.iconst(Type::I64, 0);
            let hi = m.iconst(Type::I64, 0);
            let z = m.iconcat(lo, hi);
            m.isub128(z, a)
        } else if m.value_type(a).is_float() {
            m.fneg(a)
        } else {
            m.ineg(a)
        }
    }
    pub fn bnot(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let (lo, hi) = m.isplit(a);
            let (lo, hi) = (m.bnot(lo), m.bnot(hi));
            m.iconcat(lo, hi)
        } else {
            m.bnot(a)
        }
    }
    fn imm(self, a: Value, x: i64) -> (Self, Value) {
        let t = self.0.m.value_type(a);
        let k = Ins(&mut *self.0).iconst(t, x);
        (self, k)
    }
    pub fn iadd_imm(self, a: Value, x: i64) -> Value {
        let (s, k) = self.imm(a, x);
        s.iadd(a, k)
    }
    pub fn iadd_imm_s(self, a: Value, x: i64) -> Value {
        self.iadd_imm(a, x)
    }
    pub fn imul_imm_s(self, a: Value, x: i64) -> Value {
        let (s, k) = self.imm(a, x);
        s.imul(a, k)
    }
    pub fn band_imm_u(self, a: Value, x: i64) -> Value {
        let (s, k) = self.imm(a, x);
        s.band(a, k)
    }
    pub fn bxor_imm_u(self, a: Value, x: i64) -> Value {
        let (s, k) = self.imm(a, x);
        s.bxor(a, k)
    }
    pub fn ushr_imm_u(self, a: Value, x: i64) -> Value {
        let k = Ins(&mut *self.0).iconst(Type::I64, x);
        self.ushr(a, k)
    }
    pub fn sshr_imm_s(self, a: Value, x: i64) -> Value {
        let k = Ins(&mut *self.0).iconst(Type::I64, x);
        self.sshr(a, k)
    }
    pub fn icmp(self, cc: IntCC, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.icmp128(cc, a, b) } else { m.icmp(cc, a, b) }
    }
    pub fn icmp_imm(self, cc: IntCC, a: Value, x: i64) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            // (Sign-extend the 64-bit immediate and compare)
            let lo = m.iconst(Type::I64, x);
            let hi = m.iconst(Type::I64, if x < 0 { -1 } else { 0 });
            let k = m.iconcat(lo, hi);
            m.icmp128(cc, a, k)
        } else {
            let (s, k) = self.imm(a, x);
            s.icmp(cc, a, k)
        }
    }
    pub fn icmp_imm_u(self, cc: IntCC, a: Value, x: i64) -> Value {
        self.icmp_imm(cc, a, x)
    }
    pub fn icmp_imm_s(self, cc: IntCC, a: Value, x: i64) -> Value {
        self.icmp_imm(cc, a, x)
    }
    pub fn select(self, c: Value, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let (al, ah) = m.isplit(a);
            let (bl, bh) = m.isplit(b);
            let lo = m.select(c, al, bl);
            let hi = m.select(c, ah, bh);
            m.iconcat(lo, hi)
        } else {
            m.select(c, a, b)
        }
    }
    pub fn uextend(self, t: Type, a: Value) -> Value {
        let m = &mut self.0.m;
        if t == Type::I128 {
            let a = if m.value_type(a) == Type::I64 { a } else { m.uextend(Type::I64, a) };
            m.extend128(a, false)
        } else {
            m.uextend(t, a)
        }
    }
    pub fn sextend(self, t: Type, a: Value) -> Value {
        let m = &mut self.0.m;
        if t == Type::I128 {
            let a = if m.value_type(a) == Type::I64 { a } else { m.sextend(Type::I64, a) };
            m.extend128(a, true)
        } else {
            m.sextend(t, a)
        }
    }
    pub fn ireduce(self, t: Type, a: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) { m.reduce128(t, a) } else { m.ireduce(t, a) }
    }
    pub fn iconcat(mut self, lo: Value, hi: Value) -> Value {
        self.m().iconcat(lo, hi)
    }
    pub fn isplit(mut self, v: Value) -> (Value, Value) {
        self.m().isplit(v)
    }
    pub fn uadd_overflow(self, a: Value, b: Value) -> (Value, Value) {
        let m = &mut self.0.m;
        if is128(m, a) {
            let r = m.iadd128(a, b);
            let of = m.icmp128(IntCC::UnsignedLessThan, r, a);
            return (r, of);
        }
        m.uadd_overflow(a, b)
    }
    pub fn usub_overflow(self, a: Value, b: Value) -> (Value, Value) {
        let m = &mut self.0.m;
        if is128(m, a) {
            let r = m.isub128(a, b);
            let of = m.icmp128(IntCC::UnsignedLessThan, a, b);
            return (r, of);
        }
        m.usub_overflow(a, b)
    }
    pub fn sadd_overflow(self, a: Value, b: Value) -> (Value, Value) {
        let m = &mut self.0.m;
        if is128(m, a) {
            let r = m.iadd128(a, b);
            let x = m.bxor128(a, r);
            let y = m.bxor128(b, r);
            let w = m.band128(x, y);
            let lo = m.iconst(Type::I64, 0);
            let z = m.iconcat(lo, lo);
            let of = m.icmp128(IntCC::SignedLessThan, w, z);
            return (r, of);
        }
        m.sadd_overflow(a, b)
    }
    pub fn ssub_overflow(self, a: Value, b: Value) -> (Value, Value) {
        let m = &mut self.0.m;
        if is128(m, a) {
            let r = m.isub128(a, b);
            let x = m.bxor128(a, b);
            let y = m.bxor128(a, r);
            let w = m.band128(x, y);
            let lo = m.iconst(Type::I64, 0);
            let z = m.iconcat(lo, lo);
            let of = m.icmp128(IntCC::SignedLessThan, w, z);
            return (r, of);
        }
        m.ssub_overflow(a, b)
    }
    pub fn umul_overflow(mut self, a: Value, b: Value) -> (Value, Value) {
        self.m().umul_overflow(a, b)
    }
    pub fn smul_overflow(mut self, a: Value, b: Value) -> (Value, Value) {
        self.m().smul_overflow(a, b)
    }
    pub fn umulhi(mut self, a: Value, b: Value) -> Value {
        self.m().umulhi(a, b)
    }
    pub fn clz(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if !is128(m, a) {
            return m.clz(a);
        }
        // (If the upper half is 0, 64 + clz of the lower half)
        let (lo, hi) = m.isplit(a);
        let zh = m.icmp_imm(IntCC::Equal, hi, 0);
        let cl = m.clz(lo);
        let k = m.iconst(Type::I64, 64);
        let cl = m.iadd(cl, k);
        let ch = m.clz(hi);
        let r = m.select(zh, cl, ch);
        m.extend128(r, false)
    }
    pub fn ctz(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if !is128(m, a) {
            return m.ctz(a);
        }
        let (lo, hi) = m.isplit(a);
        let zl = m.icmp_imm(IntCC::Equal, lo, 0);
        let th = m.ctz(hi);
        let k = m.iconst(Type::I64, 64);
        let th = m.iadd(th, k);
        let tl = m.ctz(lo);
        let r = m.select(zl, th, tl);
        m.extend128(r, false)
    }
    pub fn popcnt(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if !is128(m, a) {
            return m.popcnt(a);
        }
        let (lo, hi) = m.isplit(a);
        let pl = m.popcnt(lo);
        let ph = m.popcnt(hi);
        let r = m.iadd(pl, ph);
        m.extend128(r, false)
    }
    pub fn bswap(mut self, a: Value) -> Value {
        self.m().bswap(a)
    }
    pub fn atomic_load(mut self, t: Type, a: Value) -> Value {
        self.m().atomic_load(t, a)
    }
    pub fn atomic_store(mut self, v: Value, a: Value) {
        self.m().atomic_store(v, a)
    }
    pub fn atomic_rmw(mut self, op: crate::ir::AtomicOp, a: Value, x: Value) -> Value {
        self.m().atomic_rmw(op, a, x)
    }
    pub fn atomic_cas(mut self, a: Value, expected: Value, new: Value) -> Value {
        self.m().atomic_cas(a, expected, new)
    }
    pub fn atomic_not(mut self, ty: Type, a: Value) {
        self.m().atomic_not(ty, a)
    }
    pub fn fence(mut self) {
        self.m().fence()
    }
    pub fn smin(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let c = m.icmp128(IntCC::SignedLessThan, a, b);
            return Ins(&mut *self.0).select(c, a, b);
        }
        m.smin(a, b)
    }
    pub fn umin(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let c = m.icmp128(IntCC::UnsignedLessThan, a, b);
            return Ins(&mut *self.0).select(c, a, b);
        }
        m.umin(a, b)
    }
    pub fn smax(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let c = m.icmp128(IntCC::SignedGreaterThan, a, b);
            return Ins(&mut *self.0).select(c, a, b);
        }
        m.smax(a, b)
    }
    pub fn umax(self, a: Value, b: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            let c = m.icmp128(IntCC::UnsignedGreaterThan, a, b);
            return Ins(&mut *self.0).select(c, a, b);
        }
        m.umax(a, b)
    }
    pub fn iabs(self, a: Value) -> Value {
        let m = &mut self.0.m;
        if is128(m, a) {
            // (If negative, 0 - a)
            let lo = m.iconst(Type::I64, 0);
            let z = m.iconcat(lo, lo);
            let neg = m.icmp128(IntCC::SignedLessThan, a, z);
            let na = m.isub128(z, a);
            return Ins(&mut *self.0).select(neg, na, a);
        }
        m.iabs(a)
    }

    // --- Floating point ----------------------------------------------------
    pub fn fadd(mut self, a: Value, b: Value) -> Value {
        self.m().fadd(a, b)
    }
    pub fn fsub(mut self, a: Value, b: Value) -> Value {
        self.m().fsub(a, b)
    }
    pub fn fmul(mut self, a: Value, b: Value) -> Value {
        self.m().fmul(a, b)
    }
    pub fn fdiv(mut self, a: Value, b: Value) -> Value {
        self.m().fdiv(a, b)
    }
    pub fn sqrt(mut self, a: Value) -> Value {
        self.m().sqrt(a)
    }
    pub fn floor(mut self, a: Value) -> Value {
        self.m().floor(a)
    }
    pub fn ceil(mut self, a: Value) -> Value {
        self.m().ceil(a)
    }
    pub fn trunc(mut self, a: Value) -> Value {
        self.m().trunc(a)
    }
    pub fn fneg(mut self, a: Value) -> Value {
        self.m().fneg(a)
    }
    pub fn fabs(mut self, a: Value) -> Value {
        self.m().fabs(a)
    }
    pub fn fcopysign(mut self, a: Value, b: Value) -> Value {
        self.m().fcopysign(a, b)
    }
    pub fn fma(mut self, a: Value, b: Value, c: Value) -> Value {
        self.m().fma(a, b, c)
    }
    pub fn bitcast(mut self, t: Type, _: MemFlagsData, a: Value) -> Value {
        self.m().bitcast(t, a)
    }
    pub fn fcmp(mut self, cc: FloatCC, a: Value, b: Value) -> Value {
        self.m().fcmp(cc, a, b)
    }
    pub fn fpromote(mut self, _: Type, a: Value) -> Value {
        self.m().fpromote(a)
    }
    pub fn fdemote(mut self, _: Type, a: Value) -> Value {
        self.m().fdemote(a)
    }
    pub fn fcvt_from_sint(self, t: Type, a: Value) -> Value {
        let m = &mut self.0.m;
        let a = match m.value_type(a) {
            Type::I64 => a,
            Type::I128 => m.reduce128(Type::I64, a),
            _ => m.sextend(Type::I64, a),
        };
        m.fcvt_from_sint(t, a)
    }
    pub fn fcvt_from_uint(self, t: Type, a: Value) -> Value {
        let m = &mut self.0.m;
        let a = match m.value_type(a) {
            Type::I64 => a,
            Type::I128 => m.reduce128(Type::I64, a),
            _ => m.uextend(Type::I64, a),
        };
        m.fcvt_from_uint(t, a)
    }
    pub fn fcvt_to_sint_sat(mut self, t: Type, a: Value) -> Value {
        self.m().fcvt_to_sint_sat(t, a)
    }
    pub fn fcvt_to_uint_sat(mut self, t: Type, a: Value) -> Value {
        self.m().fcvt_to_uint_sat(t, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_discards_only_new_constants_even_when_value_numbers_are_reused() {
        let mut b = FunctionBuilder::new(&Signature::default());
        let first = b.ins().iconst(Type::I64, -1);
        let literal = b.ins().iconst(Type::I32, 42);
        b.editable_operand(literal);
        let before = b.mark();
        let temp = b.ins().iconst(Type::I32, 7);
        let nested = b.mark();
        let nan = b.ins().f64const(f64::NAN);
        assert!(b.is_nan_const(nan));
        b.rollback(nested);
        let finite = b.ins().f64const(2.0);
        assert_eq!(nan.0, finite.0);
        assert!(!b.is_nan_const(finite));
        assert_eq!(b.iconst_value(temp), Some(7));
        b.rollback(before);
        let replacement = b.ins().f32const(1.0);
        assert_eq!(temp.0, replacement.0);
        assert_eq!(b.iconst_value(replacement), None);
        assert_eq!(b.iconst_value(literal), None);
        assert_eq!(b.iconst_value(first), Some(-1));
    }
}
