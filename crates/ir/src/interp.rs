//! Runs recorded functions (Recorder): the value of a constant that only running its `const fn`s gives. The memory is
//! the machine's own, in segments, so a bad access is an error here and not a crash of the compiler; what a const
//! context has no use for (SIMD, calls of the system's functions) is an error too

use super::{FloatCC, IntCC, Op, Recorder, StackSlot, Type, Value};
use std::collections::HashMap;
use std::rc::Rc;

/// A function to run: its recording, the slots zeroed at its entry, its anonymous data and the pointers in it (data,
/// offset, the data it points to)
pub struct Loaded {
    pub rec: Recorder,
    pub late: Vec<StackSlot>,
    pub datas: Vec<Vec<u8>>,
    pub data_relocs: Vec<(u32, u32, u32)>,
}

/// Where the functions come from: the one a symbol of a recording (`\x01f12`) names. Of a static (`\x01s3`), its
/// bytes as the only data
pub type Load<'a> = dyn FnMut(&str) -> Result<Loaded, String> + 'a;

struct Code {
    rec: Recorder,
    late: Vec<u32>,
    /// Where each block's instructions start, and where they go on after the ones of another block in their middle (a
    /// panic's), by the place those start
    starts: Vec<usize>,
    resumes: HashMap<usize, usize>,
    /// Each slot's place in the frame and its size
    slots: Vec<(u64, usize)>,
    frame: usize,
    /// The names of the functions it calls, by FuncRef
    funcs: Vec<Rc<str>>,
    /// The addresses of its data
    datas: Vec<u64>,
}

pub struct Machine<'a> {
    load: Box<Load<'a>>,
    codes: HashMap<Rc<str>, Rc<Code>>,
    /// The segments: segment k is at the address (k + 1) << 32. None: a frame that was left
    mem: Vec<Option<Vec<u8>>>,
    statics: HashMap<Rc<str>, u64>,
    /// The functions whose address was taken: number k is at FN_BASE + 16 * k
    fns: Vec<Rc<str>>,
    steps: u64,
    depth: u32,
    /// After an error, the functions that were running, the last one called first
    pub trail: Vec<Rc<str>>,
}

const FN_BASE: u64 = 1 << 63;
/// (a recursion deeper than this is left to the error of a constant that cannot be evaluated)
const MAX_DEPTH: u32 = 256;

fn mask(t: Type, x: u128) -> u128 {
    match t.bits() {
        n if n >= 128 => x,
        n => x & ((1 << n) - 1),
    }
}

fn signed(t: Type, x: u128) -> i128 {
    let n = 128 - t.bits().min(128);
    ((x << n) as i128) >> n
}

fn compare<T: PartialOrd>(cc: IntCC, a: T, b: T) -> bool {
    match cc {
        IntCC::Equal => a == b,
        IntCC::NotEqual => a != b,
        IntCC::SignedLessThan | IntCC::UnsignedLessThan => a < b,
        IntCC::SignedLessThanOrEqual | IntCC::UnsignedLessThanOrEqual => a <= b,
        IntCC::SignedGreaterThan | IntCC::UnsignedGreaterThan => a > b,
        IntCC::SignedGreaterThanOrEqual | IntCC::UnsignedGreaterThanOrEqual => a >= b,
    }
}

fn icmp(cc: IntCC, t: Type, a: u128, b: u128) -> u128 {
    (if cc.signed() { compare(cc, signed(t, a), signed(t, b)) } else { compare(cc, a, b) }) as u128
}

/// A float's value (an f32's is an f64 exactly)
fn float(t: Type, x: u128) -> f64 {
    if t == Type::F32 { f32::from_bits(x as u32) as f64 } else { f64::from_bits(x as u64) }
}

fn float_bits(t: Type, x: f64) -> u128 {
    if t == Type::F32 { (x as f32).to_bits() as u128 } else { x.to_bits() as u128 }
}

/// The result of an operation on two integers and whether it is not the exact one
fn overflowing(op: &Op, t: Type, a: u128, b: u128) -> (u128, u128) {
    let (sa, sb) = (signed(t, a), signed(t, b));
    let ((r, o), is_signed) = match op {
        Op::UaddOverflow(..) => (a.overflowing_add(b), false),
        Op::UsubOverflow(..) => (a.overflowing_sub(b), false),
        Op::UmulOverflow(..) => (a.overflowing_mul(b), false),
        Op::SaddOverflow(..) => (wide(sa.overflowing_add(sb)), true),
        Op::SsubOverflow(..) => (wide(sa.overflowing_sub(sb)), true),
        _ => (wide(sa.overflowing_mul(sb)), true),
    };
    let kept = mask(t, r);
    let exact = if is_signed { signed(t, kept) as u128 == r } else { kept == r };
    (kept, (o || !exact) as u128)
}

fn wide((x, o): (i128, bool)) -> (u128, bool) {
    (x as u128, o)
}

impl<'a> Machine<'a> {
    /// steps: the instructions it may run before it gives up
    pub fn new(load: Box<Load<'a>>, steps: u64) -> Machine<'a> {
        Machine { load, codes: HashMap::new(), mem: vec![], statics: HashMap::new(), fns: vec![], steps, depth: 0, trail: vec![] }
    }

    fn alloc(&mut self, bytes: Vec<u8>) -> u64 {
        self.mem.push(Some(bytes));
        (self.mem.len() as u64) << 32
    }

    fn place(&self, addr: u64, n: usize) -> Result<(usize, usize), String> {
        let (k, at) = ((addr >> 32) as usize, (addr & 0xffff_ffff) as usize);
        match k.checked_sub(1).and_then(|k| self.mem.get(k)) {
            Some(Some(s)) if at + n <= s.len() => Ok((k - 1, at)),
            _ => Err("a memory access out of bounds".into()),
        }
    }

    fn bytes(&self, addr: u64, n: usize) -> Result<&[u8], String> {
        if n == 0 {
            return Ok(&[]);
        }
        let (k, at) = self.place(addr, n)?;
        Ok(&self.mem[k].as_ref().unwrap()[at..at + n])
    }

    fn bytes_mut(&mut self, addr: u64, n: usize) -> Result<&mut [u8], String> {
        if n == 0 {
            return Ok(&mut []);
        }
        let (k, at) = self.place(addr, n)?;
        Ok(&mut self.mem[k].as_mut().unwrap()[at..at + n])
    }

    fn code(&mut self, symbol: &str) -> Result<Rc<Code>, String> {
        if let Some(c) = self.codes.get(symbol) {
            return Ok(c.clone());
        }
        let Loaded { rec, late, datas, data_relocs } = (self.load)(symbol)?;
        let datas: Vec<u64> = datas.into_iter().map(|d| self.alloc(d)).collect();
        for (data, at, to) in data_relocs {
            let to = datas[to as usize];
            self.bytes_mut(datas[data as usize] + at as u64, 8)?.copy_from_slice(&to.to_le_bytes());
        }
        let mut c = Code { starts: vec![usize::MAX; rec.blocks.len()], resumes: HashMap::new(), late: late.iter().map(|s| s.0).collect(), rec, slots: vec![], frame: 0, funcs: vec![], datas };
        let mut left = vec![None; c.rec.blocks.len()];
        let mut block = None;
        for (k, op) in c.rec.ops.iter().enumerate() {
            match op {
                Op::SwitchToBlock(b) => {
                    if let Some(block) = block.replace(b.0 as usize) {
                        left[block] = Some(k);
                    }
                    match left[b.0 as usize] {
                        Some(at) => _ = c.resumes.insert(at, k + 1),
                        None => c.starts[b.0 as usize] = k + 1,
                    }
                }
                Op::CreateStackSlot(size, align) => {
                    let at = c.frame.next_multiple_of((*align).max(1) as usize);
                    c.slots.push((at as u64, *size as usize));
                    c.frame = at + *size as usize;
                }
                Op::ImportFunction(name) => c.funcs.push(name.as_str().into()),
                _ => {}
            }
        }
        let c = Rc::new(c);
        self.codes.insert(symbol.into(), c.clone());
        Ok(c)
    }

    /// Runs the function of the symbol: its results
    pub fn call(&mut self, symbol: &str, args: &[u128]) -> Result<Vec<u128>, String> {
        let arg = |k: usize| args.get(k).copied().unwrap_or(0) as u64;
        match symbol {
            "memcpy" | "memmove" => {
                let from = self.bytes(arg(1), arg(2) as usize)?.to_vec();
                self.bytes_mut(arg(0), from.len())?.copy_from_slice(&from);
                return Ok(vec![args[0]]);
            }
            "memset" => {
                self.bytes_mut(arg(0), arg(2) as usize)?.fill(arg(1) as u8);
                return Ok(vec![args[0]]);
            }
            "memcmp" | "bcmp" => {
                let n = arg(2) as usize;
                let order = self.bytes(arg(0), n)?.cmp(self.bytes(arg(1), n)?);
                return Ok(vec![mask(Type::I32, order as i32 as u128)]);
            }
            _ if !symbol.starts_with('\x01') => return Err(format!("a call of `{symbol}`")),
            _ => {}
        }
        if self.depth == MAX_DEPTH {
            return Err("the recursion is too deep".into());
        }
        let code = self.code(symbol)?;
        let frame = self.alloc(vec![0; code.frame]);
        let at = self.mem.len() - 1;
        self.depth += 1;
        let r = self.run(&code, frame, args);
        self.depth -= 1;
        if r.is_err() {
            self.trail.push(symbol.into());
        }
        // (the segments a frame's callees took are after it, and left; the data of a function loaded since is not)
        self.mem[at] = None;
        while self.mem.last().is_some_and(Option::is_none) {
            self.mem.pop();
        }
        r
    }

    /// The address of a function or a static
    fn symbol(&mut self, name: &str) -> Result<u64, String> {
        if name.starts_with("\x01f") {
            let k = self.fns.iter().position(|f| **f == *name).unwrap_or_else(|| {
                self.fns.push(name.into());
                self.fns.len() - 1
            });
            return Ok(FN_BASE + 16 * k as u64);
        }
        if let Some(&at) = self.statics.get(name) {
            return Ok(at);
        }
        let bytes = (self.load)(name)?.datas.pop().ok_or("a static without a value")?;
        let at = self.alloc(bytes);
        self.statics.insert(name.into(), at);
        Ok(at)
    }

    fn run(&mut self, code: &Code, frame: u64, args: &[u128]) -> Result<Vec<u128>, String> {
        let rec = &code.rec;
        let mut v = vec![0u128; rec.vt.len()];
        if args.len() != rec.params.len() {
            return Err("a call with other arguments than the function's parameters".into());
        }
        v[..args.len()].copy_from_slice(args);
        let mut vars = vec![0u128; rec.vars.len()];
        for &s in &code.late {
            let (at, n) = code.slots[s as usize];
            self.bytes_mut(frame + at, n)?.fill(0);
        }
        let ty = |x: &Value| rec.vt[x.0 as usize];
        // (the first block is the entry)
        let mut pc = code.starts.first().copied().unwrap_or(0);
        loop {
            let Some(op) = rec.ops.get(pc) else { return Err("a block without an end".into()) };
            self.steps = self.steps.checked_sub(1).ok_or("the evaluation takes too long")?;
            let get = |x: &Value| v[x.0 as usize];
            if let Op::SwitchToBlock(_) = op {
                pc = *code.resumes.get(&pc).ok_or("a block without an end")?;
                continue;
            }
            let mut to = None;
            // (an operation of one or two operands of one type)
            let one = |x: &Value, f: &dyn Fn(Type, u128) -> u128| f(ty(x), get(x));
            let two = |x: &Value, y: &Value, f: &dyn Fn(Type, u128, u128) -> u128| f(ty(x), get(x), get(y));
            let shift = |t: Type, y: u128| (y % t.bits() as u128) as u32;
            let result: Option<u128> = match op {
                Op::SwitchToBlock(_) => unreachable!(),
                Op::CreateBlock | Op::AppendBlockParam(..) | Op::DeclareVar(_) | Op::CreateStackSlot(..)
                | Op::ImportFunction(_) | Op::Fence => None,
                Op::DefVar(x, y) => {
                    vars[x.0 as usize] = get(y);
                    None
                }
                Op::UseVar(x) => Some(vars[x.0 as usize]),
                Op::Iconst(_, x) => Some(*x as i128 as u128),
                Op::Iadd(x, y) | Op::Iadd128(x, y) => Some(get(x).wrapping_add(get(y))),
                Op::Isub(x, y) | Op::Isub128(x, y) => Some(get(x).wrapping_sub(get(y))),
                Op::Imul(x, y) | Op::Imul128(x, y) => Some(get(x).wrapping_mul(get(y))),
                Op::Band(x, y) | Op::Band128(x, y) => Some(get(x) & get(y)),
                Op::Bor(x, y) | Op::Bor128(x, y) => Some(get(x) | get(y)),
                Op::Bxor(x, y) | Op::Bxor128(x, y) => Some(get(x) ^ get(y)),
                Op::IaddImm(x, y) => Some(get(x).wrapping_add(*y as i128 as u128)),
                Op::Udiv(x, y) | Op::Udiv128(x, y) => Some(get(x).checked_div(get(y)).ok_or("a division by zero")?),
                Op::Urem(x, y) | Op::Urem128(x, y) => Some(get(x).checked_rem(get(y)).ok_or("a division by zero")?),
                Op::Sdiv(x, y) | Op::Sdiv128(x, y) => {
                    let q = signed(ty(x), get(x)).checked_div(signed(ty(y), get(y))).ok_or("a division that overflows")? as u128;
                    if signed(ty(x), mask(ty(x), q)) as u128 != q {
                        return Err("a division that overflows".into());
                    }
                    Some(q)
                }
                Op::Srem(x, y) | Op::Srem128(x, y) => Some(signed(ty(x), get(x)).checked_rem(signed(ty(y), get(y))).ok_or("a division by zero")? as u128),
                Op::Ishl(x, y) | Op::Ishl128(x, y) => Some(get(x) << shift(ty(x), get(y))),
                Op::Ushr(x, y) | Op::Ushr128(x, y) => Some(get(x) >> shift(ty(x), get(y))),
                Op::Sshr(x, y) | Op::Sshr128(x, y) => Some((signed(ty(x), get(x)) >> shift(ty(x), get(y))) as u128),
                Op::Rotl(x, y) => Some(two(x, y, &|t, x, y| x << shift(t, y) | (x >> 1) >> (t.bits() - 1 - shift(t, y)))),
                Op::Rotr(x, y) => Some(two(x, y, &|t, x, y| x >> shift(t, y) | (x << 1) << (t.bits() - 1 - shift(t, y)))),
                Op::Ineg(x) => Some(get(x).wrapping_neg()),
                Op::Bnot(x) => Some(!get(x)),
                Op::Icmp(cc, x, y) | Op::Icmp128(cc, x, y) => Some(icmp(*cc, ty(x), get(x), get(y))),
                Op::IcmpImm(cc, x, y) => Some(icmp(*cc, ty(x), get(x), mask(ty(x), *y as i128 as u128))),
                Op::Select(c, x, y) => Some(if get(c) != 0 { get(x) } else { get(y) }),
                Op::Uextend(_, x) | Op::Ireduce(_, x) | Op::Reduce128(_, x) | Op::Bitcast(_, x) | Op::Extend128(x, false) => Some(get(x)),
                Op::Sextend(_, x) | Op::Extend128(x, true) => Some(signed(ty(x), get(x)) as u128),
                Op::Iconcat(lo, hi) => Some(get(lo) | get(hi) << 64),
                Op::Isplit(x) => {
                    let (x, r) = (get(x), &rec.res[pc]);
                    v[r[0] as usize] = mask(Type::I64, x);
                    v[r[1] as usize] = x >> 64;
                    None
                }
                Op::UaddOverflow(x, y) | Op::UsubOverflow(x, y) | Op::UmulOverflow(x, y) | Op::SaddOverflow(x, y) | Op::SsubOverflow(x, y)
                | Op::SmulOverflow(x, y) => {
                    let (x, o) = overflowing(op, ty(x), get(x), get(y));
                    let r = &rec.res[pc];
                    v[r[0] as usize] = x;
                    v[r[1] as usize] = o;
                    None
                }
                Op::Umulhi(x, y) => Some(get(x).wrapping_mul(get(y)) >> ty(x).bits()),
                Op::Clz(x) => Some(one(x, &|t, x| (x.leading_zeros() - (128 - t.bits())) as u128)),
                Op::Ctz(x) => Some(one(x, &|t, x| x.trailing_zeros().min(t.bits()) as u128)),
                Op::Popcnt(x) => Some(get(x).count_ones() as u128),
                Op::Bswap(x) => Some(one(x, &|t, x| x.swap_bytes() >> (128 - t.bits()))),
                Op::Iabs(x) => Some(one(x, &|t, x| signed(t, x).unsigned_abs())),
                Op::Umin(x, y) => Some(get(x).min(get(y))),
                Op::Umax(x, y) => Some(get(x).max(get(y))),
                Op::Smin(x, y) => Some(two(x, y, &|t, x, y| signed(t, x).min(signed(t, y)) as u128)),
                Op::Smax(x, y) => Some(two(x, y, &|t, x, y| signed(t, x).max(signed(t, y)) as u128)),
                Op::Load(t, addr, off) if !matches!(t, Type::Vec(_)) => {
                    let mut b = [0; 16];
                    let from = self.bytes((get(addr) as u64).wrapping_add_signed(*off as i64), t.bytes() as usize)?;
                    b[..from.len()].copy_from_slice(from);
                    Some(u128::from_le_bytes(b))
                }
                Op::AtomicLoad(t, addr) => {
                    let mut b = [0; 16];
                    let from = self.bytes(get(addr) as u64, t.bytes() as usize)?;
                    b[..from.len()].copy_from_slice(from);
                    Some(u128::from_le_bytes(b))
                }
                Op::Store(x, addr, off) if !matches!(ty(x), Type::Vec(_)) => {
                    let (n, b) = (ty(x).bytes() as usize, get(x).to_le_bytes());
                    self.bytes_mut((get(addr) as u64).wrapping_add_signed(*off as i64), n)?.copy_from_slice(&b[..n]);
                    None
                }
                Op::AtomicStore(x, addr) => {
                    let (n, b) = (ty(x).bytes() as usize, get(x).to_le_bytes());
                    self.bytes_mut(get(addr) as u64, n)?.copy_from_slice(&b[..n]);
                    None
                }
                Op::StackAddr(s, off) => Some((frame + code.slots[s.0 as usize].0).wrapping_add_signed(*off as i64) as u128),
                Op::SymbolAddr(name) => Some(match name.strip_prefix("\x01d").and_then(|k| k.parse::<usize>().ok()) {
                    Some(k) => code.datas[k] as u128,
                    None => self.symbol(name)? as u128,
                }),
                Op::Jump(b, args) => {
                    to = Some((*b, args));
                    None
                }
                Op::Brif(c, b1, args1, b2, args2) => {
                    to = Some(if get(c) != 0 { (*b1, args1) } else { (*b2, args2) });
                    None
                }
                Op::Return_(xs) => return Ok(xs.iter().map(get).collect()),
                Op::Call(..) | Op::CallIndirect(..) => {
                    let (name, args) = match op {
                        Op::Call(f, args, _) => (code.funcs[f.0 as usize].clone(), args),
                        Op::CallIndirect(p, args, _) => {
                            let k = (get(p) as u64).checked_sub(FN_BASE).ok_or("a call of no function")? / 16;
                            (self.fns.get(k as usize).ok_or("a call of no function")?.clone(), args)
                        }
                        _ => unreachable!(),
                    };
                    let args: Vec<u128> = args.iter().map(get).collect();
                    let r = self.call(&name, &args)?;
                    for (&to, x) in rec.res[pc].iter().zip(r) {
                        v[to as usize] = mask(rec.vt[to as usize], x);
                    }
                    None
                }
                Op::Trap | Op::TrapCode(_) => return Err("a panic".into()),
                Op::Trapz(c) | Op::TrapzCode(c, _) if get(c) == 0 => return Err("a panic".into()),
                Op::Trapnz(c) | Op::TrapnzCode(c, _) if get(c) != 0 => return Err("a panic".into()),
                Op::Trapz(_) | Op::TrapzCode(..) | Op::Trapnz(_) | Op::TrapnzCode(..) => None,
                Op::F64const(x) => Some(x.to_bits() as u128),
                Op::F32const(x) => Some(x.to_bits() as u128),
                // (an f32's sum, product or quotient rounded from the f64 one is the f32 one: an f64 has more than twice
                // an f32's digits)
                Op::Fadd(x, y) => Some(two(x, y, &|t, x, y| float_bits(t, float(t, x) + float(t, y)))),
                Op::Fsub(x, y) => Some(two(x, y, &|t, x, y| float_bits(t, float(t, x) - float(t, y)))),
                Op::Fmul(x, y) => Some(two(x, y, &|t, x, y| float_bits(t, float(t, x) * float(t, y)))),
                Op::Fdiv(x, y) => Some(two(x, y, &|t, x, y| float_bits(t, float(t, x) / float(t, y)))),
                Op::Floor(x) => Some(one(x, &|t, x| float_bits(t, float(t, x).floor()))),
                Op::Ceil(x) => Some(one(x, &|t, x| float_bits(t, float(t, x).ceil()))),
                Op::Trunc(x) => Some(one(x, &|t, x| float_bits(t, float(t, x).trunc()))),
                Op::Fneg(x) => Some(one(x, &|t, x| x ^ 1 << (t.bits() - 1))),
                Op::Fabs(x) => Some(one(x, &|t, x| x & !(1 << (t.bits() - 1)))),
                Op::Fcopysign(x, y) => Some(two(x, y, &|t, x, y| {
                    let sign = 1 << (t.bits() - 1);
                    x & !sign | y & sign
                })),
                Op::Fcmp(cc, x, y) => {
                    let (x, y) = (float(ty(x), get(x)), float(ty(y), get(y)));
                    Some(match cc {
                        FloatCC::Equal => x == y,
                        FloatCC::NotEqual => x != y,
                        FloatCC::LessThan => x < y,
                        FloatCC::LessThanOrEqual => x <= y,
                        FloatCC::GreaterThan => x > y,
                        FloatCC::GreaterThanOrEqual => x >= y,
                        FloatCC::Unordered => x.is_nan() || y.is_nan(),
                    } as u128)
                }
                Op::Fpromote(x) => Some(float_bits(Type::F64, float(Type::F32, get(x)))),
                Op::Fdemote(x) => Some(float_bits(Type::F32, float(Type::F64, get(x)))),
                Op::FcvtFromSint(t, x) => {
                    let x = signed(ty(x), get(x));
                    Some(if *t == Type::F32 { (x as f32).to_bits() as u128 } else { (x as f64).to_bits() as u128 })
                }
                Op::FcvtFromUint(t, x) => {
                    let x = get(x);
                    Some(if *t == Type::F32 { (x as f32).to_bits() as u128 } else { (x as f64).to_bits() as u128 })
                }
                Op::FcvtToSintSat(t, x) => {
                    let max = (1i128 << (t.bits().min(127) - 1)) - 1;
                    Some((float(ty(x), get(x)) as i128).clamp(-max - 1, max) as u128)
                }
                Op::FcvtToUintSat(t, x) => Some((float(ty(x), get(x)) as u128).min(mask(*t, u128::MAX))),
                Op::Sqrt(_) | Op::Fma(..) | Op::Load(..) | Op::Store(..) | Op::Vconst(_) | Op::Simd(..) | Op::AtomicRmw(..)
                | Op::AtomicCas(..) | Op::AtomicNot(..) => return Err("an operation no constant has".into()),
            };
            if let Some(x) = result {
                let r = rec.res[pc][0] as usize;
                v[r] = mask(rec.vt[r], x);
            }
            pc += 1;
            if let Some((b, args)) = to {
                let args: Vec<u128> = args.iter().map(|x| v[x.0 as usize]).collect();
                for (p, x) in rec.blocks[b.0 as usize].iter().zip(args) {
                    v[p.0 as usize] = x;
                }
                pc = code.starts[b.0 as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(rec: Recorder) -> Loaded {
        Loaded { rec, late: vec![], datas: vec![], data_relocs: vec![] }
    }

    /// `fn sum(n: u64) -> u64`, a loop over block parameters that keeps its total in a stack slot. A
    /// check's block is in the middle of the loop's
    fn sum() -> Recorder {
        let mut r = Recorder::new(vec![Type::I64], vec![Type::I64]);
        let (entry, head, body, end) = (r.create_block(), r.create_block(), r.create_block(), r.create_block());
        let n = r.func_params()[0];
        r.switch_to_block(entry);
        let s = r.create_stack_slot(8, 8);
        let (zero, at) = (r.iconst(Type::I64, 0), r.stack_addr(s, 0));
        r.store(zero, at, 0);
        let i = r.append_block_param(head, Type::I64);
        r.jump(head, &[zero]);
        r.switch_to_block(head);
        let more = r.icmp(IntCC::UnsignedLessThan, i, n);
        r.brif(more, body, &[], end, &[]);
        r.switch_to_block(body);
        let (at, next) = (r.stack_addr(s, 0), r.iadd_imm(i, 1));
        let t = r.load(Type::I64, at, 0);
        let (t, over) = r.uadd_overflow(t, next);
        let (panic, sound) = (r.create_block(), r.create_block());
        r.switch_to_block(panic);
        r.trap();
        r.switch_to_block(body);
        r.brif(over, panic, &[], sound, &[]);
        r.switch_to_block(sound);
        r.store(t, at, 0);
        r.jump(head, &[next]);
        r.switch_to_block(end);
        let at = r.stack_addr(s, 0);
        let t = r.load(Type::I64, at, 0);
        r.return_(&[t]);
        r
    }

    #[test]
    fn loops_calls_and_limits() {
        let run = |symbol: &str, args: &[u128], steps| {
            let load = |name: &str| match name {
                "\x01f0" => Ok(loaded(sum())),
                // (sum(x) + sum(x + 1), the second through a pointer)
                "\x01f1" => {
                    let mut r = Recorder::new(vec![Type::I64], vec![Type::I64]);
                    let (b, x) = (r.create_block(), r.func_params()[0]);
                    r.switch_to_block(b);
                    let f = r.import_function("\x01f0");
                    let a = r.call(f, &[x], &[Type::I64])[0];
                    let (p, y) = (r.symbol_addr("\x01f0"), r.iadd_imm(x, 1));
                    let c = r.call_indirect(p, &[y], &[Type::I64])[0];
                    let c = r.iadd(a, c);
                    r.return_(&[c]);
                    Ok(loaded(r))
                }
                _ => Err(format!("no {name}")),
            };
            Machine::new(Box::new(load), steps).call(symbol, args)
        };
        assert_eq!(run("\x01f0", &[10], 1000), Ok(vec![55]));
        assert_eq!(run("\x01f1", &[3], 1000), Ok(vec![16]));
        assert_eq!(run("\x01f0", &[1000], 100), Err("the evaluation takes too long".into()));
        assert_eq!(run("\x01f2", &[], 100), Err("no \x01f2".into()));
        assert_eq!(run("write", &[], 100), Err("a call of `write`".into()));
    }

    /// Reads and writes outside a frame are errors; narrow integers wrap and sign-extend as the machine's
    #[test]
    fn memory_and_narrow_integers() {
        let one = |make: fn(&mut Recorder, Value) -> Value, ret: Type, x: u128| {
            let mut r = Recorder::new(vec![Type::I8], vec![ret]);
            let (b, p) = (r.create_block(), r.func_params()[0]);
            r.switch_to_block(b);
            let y = make(&mut r, p);
            r.return_(&[y]);
            let mut r = Some(r);
            Machine::new(Box::new(move |_: &str| Ok(loaded(r.take().unwrap()))), 100).call("\x01f0", &[x]).map(|r| r[0])
        };
        assert_eq!(one(|r, x| r.iadd_imm(x, 1), Type::I8, 255), Ok(0));
        assert_eq!(one(|r, x| r.sextend(Type::I32, x), Type::I32, 0x80), Ok(0xffff_ff80));
        assert_eq!(one(|r, x| r.clz(x), Type::I8, 1), Ok(7));
        assert_eq!(one(|r, x| r.rotl(x, x), Type::I8, 0x81), Ok(0x03));
        assert_eq!(one(|r, x| r.sadd_overflow(x, x).1, Type::I8, 0x40), Ok(1));
        assert_eq!(one(|r, x| r.umul_overflow(x, x).0, Type::I8, 0x11), Ok(0x21));
        let bad = |r: &mut Recorder, x: Value| {
            let s = r.create_stack_slot(4, 4);
            let at = r.stack_addr(s, 4);
            r.store(x, at, 0);
            x
        };
        assert_eq!(one(bad, Type::I8, 1), Err("a memory access out of bounds".into()));
    }
}
