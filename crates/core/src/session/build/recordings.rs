//! Reuse the result of lowering identical recordings within a compilation.
//! A function is still parsed, type checked and recorded independently. This
//! cache precedes both the replay into minclif and the creation of CLIF IR.
//! Trap locations and local data are attached afterwards by Compiled::into_blob.
use super::{Analysis, HashMap, MIXED_X86};
use crate::acg::Compiled;
use crate::ir::{Op, Recorder, Reloc, StackSlot, Type};
use std::hash::Hasher;

type Output = (Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>);
type Literal = (u32, u32, usize);

#[derive(Default)]
pub(in crate::session) struct Lowerings {
    seen: [u64; 32],
    entries: HashMap<u64, Entry>,
    size: usize,
}

struct Entry {
    params: Vec<Type>,
    rets: Vec<Type>,
    ops: Vec<Op>,
    res: Vec<Vec<u32>>,
    zero: Vec<u32>,
    late: Vec<StackSlot>,
    sites: Vec<(usize, bool)>,
    offsets: Vec<(usize, usize)>,
    callee: Option<String>,
    output: Output,
}

// Only a normal direct function reference can be rebound. Variadic,
// ABI-adapted and external imports keep their exact spellings. Retain
// one callee so a repeated call and two different calls never alias.
fn key(rec: &Recorder) -> Option<(u64, Option<&str>)> {
    if !(16..=512).contains(&rec.ops.len()) || rec.literals.len() > 32 {
        return None;
    }
    let mut h = crate::fxhash::FxHasher::default();
    h.write_usize(rec.ops.len());
    let mut callee = None;
    for op in &rec.ops {
        match op {
            Op::Iconst(_, n) => h.write_i64(*n),
            Op::F32const(n) => h.write_u32(n.to_bits()),
            Op::F64const(n) => h.write_u64(n.to_bits()),
            Op::ImportFunction(n) if n.starts_with("\x01f") => {
                if callee.is_some_and(|old| old != n.as_str()) {
                    return None;
                }
                callee = Some(n.as_str());
            }
            Op::SymbolAddr(n) if n.starts_with("\x01f") => return None,
            _ => {}
        }
    }
    Some((h.finish(), callee))
}

impl Entry {
    fn matches(&self, rec: &Recorder, late: &[StackSlot], callee: Option<&str>) -> bool {
        self.params == rec.params
            && self.rets == rec.rets
            && self.zero == rec.zero
            && self.late == late
            && self.ops.len() == rec.ops.len()
            && self.callee.is_some() == callee.is_some()
            && self.ops.iter().zip(&rec.ops).all(|(a, b)| match (a, b) {
                // Use the representation for signed zeros and NaN payloads.
                (Op::F32const(a), Op::F32const(b)) => a.to_bits() == b.to_bits(),
                (Op::F64const(a), Op::F64const(b)) => a.to_bits() == b.to_bits(),
                (Op::ImportFunction(a), Op::ImportFunction(b)) => {
                    a == b
                        || (Some(a.as_str()) == self.callee.as_deref()
                            && Some(b.as_str()) == callee)
                }
                _ => a == b,
            })
            && self
                .sites
                .iter()
                .copied()
                .eq(rec.literals.iter().map(|&(i, line, _)| (i, line == 0)))
            && self.res == rec.res
    }

    fn emit(&self, rec: &Recorder, callee: Option<&str>, literals: &mut Vec<Literal>) -> Output {
        let (code, mut relocs, traps) = self.output.clone();
        if let (Some(from), Some(to)) = (&self.callee, callee) {
            for reloc in &mut relocs {
                if reloc.name == *from {
                    to.clone_into(&mut reloc.name);
                }
            }
        }
        for &(index, offset) in &self.offsets {
            let (_, line, column) = rec.literals[index];
            literals.push((line, column, offset));
        }
        (code, relocs, traps)
    }
}

pub(super) fn lower(
    a: &Analysis,
    c: &mut Compiled,
    literals: &mut Vec<Literal>,
) -> Result<Output, String> {
    let rec = &c.rec;
    // Only the native x86-64 backend uses these direct relocation names.
    // A wasm backend may also consume a recording through the cl callback.
    let candidate = if a.target == crate::target::Target::X86_64Linux
        && a.backend_id == 1
        && !a.prog.opt
        && c.va_start.is_none()
    {
        key(rec)
    } else {
        None
    };
    let mut record = None;
    if let Some((key, callee)) = candidate {
        let mut cache = a.lowerings.lock().unwrap();
        if let Some(e) = cache.entries.get(&key)
            && e.matches(rec, &c.late, callee)
        {
            return Ok(e.emit(rec, callee, literals));
        }
        // One-off functions need no allocation or copy for the cache.
        let slot = &mut cache.seen[(key as usize >> 6) % 32];
        let bit = 1 << (key % 64);
        if *slot & bit != 0 {
            record = Some((key, callee.map(str::to_owned)));
        }
        *slot |= bit;
    }
    let output = crate::lower::lower_tracking(
        rec,
        &c.late,
        a.prog.opt,
        a.cl,
        a.backend_id == MIXED_X86,
        literals,
    )?;
    let Some((key, callee)) = record else {
        return Ok(output);
    };
    // Offsets are emitted in machine-code order. Recover their recording
    // indices only where each source location identifies a unique operand.
    let mut offsets = Vec::with_capacity(literals.len());
    for &(line, column, offset) in literals.iter() {
        let mut hits = rec
            .literals
            .iter()
            .enumerate()
            .filter(|&(_, &(_, l, col))| (line, column) == (l, col));
        let Some((index, _)) = hits.next() else {
            return Ok(output);
        };
        if hits.next().is_some() {
            return Ok(output);
        }
        offsets.push((index, offset));
    }
    let mut cache = a.lowerings.lock().unwrap();
    if let Some(entry) = cache.entries.get(&key) {
        cache.size -= entry.ops.len();
    }
    if cache.size + rec.ops.len() > 16384 {
        cache.entries.clear();
        cache.size = 0;
    }
    cache.size += rec.ops.len();
    let sites = rec
        .literals
        .iter()
        .map(|&(i, line, _)| (i, line == 0))
        .collect();
    cache.entries.insert(
        key,
        Entry {
            params: c.rec.params.clone(),
            rets: c.rec.rets.clone(),
            zero: c.rec.zero.clone(),
            ops: std::mem::take(&mut c.rec.ops),
            res: std::mem::take(&mut c.rec.res),
            late: c.late.clone(),
            output: output.clone(),
            callee,
            sites,
            offsets,
        },
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(name: &str) -> Recorder {
        let mut rec = Recorder::new(vec![], vec![]);
        rec.import_function(name);
        rec.f32const(0.0);
        rec.f64const(f64::from_bits(0x7ff8000000000032));
        for i in 3..24 {
            rec.iconst(Type::I64, i);
        }
        rec.literals.push((4, 12, 9));
        rec
    }

    #[test]
    fn recordings_require_matching_bits_values_and_literal_operands() {
        let first = recording("\x01f1");
        let entry = Entry {
            params: vec![],
            rets: vec![],
            ops: first.ops,
            res: first.res,
            zero: vec![],
            late: vec![],
            sites: vec![(4, false)],
            offsets: vec![(0, 8)],
            callee: Some("\x01f1".into()),
            output: (
                vec![0; 16],
                vec![
                    Reloc {
                        offset: 0,
                        name: "\x01f1".into(),
                        kind: 4,
                        addend: -4,
                    },
                    Reloc {
                        offset: 4,
                        name: "\x01d1".into(),
                        kind: 2,
                        addend: -4,
                    },
                ],
                vec![(2, 1)],
            ),
        };
        let mut other = recording("\x01f2");
        other.literals[0] = (4, 44, 7);
        let same = |rec: &Recorder| entry.matches(rec, &[], key(rec).unwrap().1);
        assert!(same(&other));
        let mut sites = vec![];
        let (_, relocs, traps) = entry.emit(&other, key(&other).unwrap().1, &mut sites);
        assert_eq!(sites, [(44, 7, 8)]);
        assert_eq!(relocs[0].name, "\x01f2");
        assert_eq!(relocs[1].name, "\x01d1");
        assert_eq!(traps, [(2, 1)]);

        other.ops[1] = Op::F32const(-0.0);
        assert!(!same(&other));
        other.ops[1] = Op::F32const(0.0);
        other.ops[2] = Op::F64const(f64::from_bits(0x7ff8000000000033));
        assert!(!same(&other));
        let mut other = recording("\x01f2");
        other.literals[0].0 = 5;
        assert!(!same(&other));
        other.literals[0].0 = 4;
        other.res[4][0] += 1;
        assert!(!same(&other));
        other.import_function("\x01f3");
        assert!(key(&other).is_none());
    }
}
