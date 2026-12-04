//! Builds a program with zustc and, beside the x86-64 output, compiles each function's minclif recording with
//! Cranelift for riscv64 (the backend copied by build.rs), into one RV64 ELF relocatable object that NoCompiler's
//! `safe skeleton` reads. zustc's own build is unchanged: the RV64 code is a second lowering of the same recording.
//!
//! usage: zust-rvspike <src.rs> <outdir>   (writes <outdir>/x86, x86.o and rv64.o; OPT=1 for -O)

mod clif_rv {
    include!(concat!(env!("OUT_DIR"), "/clif_rv.rs"));
}

use minclif::{FunctionBuilder, Reloc, StackSlot};
use object::write::{Object, Relocation, StandardSection, Symbol, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, Object as _, ObjectSection as _, ObjectSymbol as _};
use object::{RelocationFlags, SymbolFlags, SymbolKind, SymbolScope};
use std::collections::HashMap;
use std::sync::Mutex;

// ELF RISC-V relocation kinds
const R_JAL: u32 = 17;
const R_CALL_PLT: u32 = 19;
const R_GOT_HI20: u32 = 20;
const R_PCREL_HI20: u32 = 23;
const R_PCREL_LO12_I: u32 = 24;

/// One function as the backend saw it: its x86-64 code (to find its name in x86.o) and its RV64 code
struct Rec {
    x86: Vec<u8>,
    rv: Result<(Vec<u8>, Vec<Reloc>), String>,
}
static RECS: Mutex<Vec<Rec>> = Mutex::new(vec![]);

fn word(c: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(c[o..o + 4].try_into().unwrap())
}

fn put(c: &mut [u8], o: usize, w: u32) {
    c[o..o + 4].copy_from_slice(&w.to_le_bytes());
}

/// What NoCompiler's RV64 subset needs that Cranelift writes otherwise
fn adapt(mut c: Vec<u8>, mut r: Vec<Reloc>, traps: &[(u32, u8)]) -> (Vec<u8>, Vec<Reloc>) {
    // A trap (Cranelift writes 4 zero bytes) becomes `jal ra, __zust_trap`: a call that does not return, as rustc's
    // panics are. (NoCompiler rejects `unimp` on any path a safe function can reach.)
    for &(o, _) in traps {
        let o = o as usize;
        if word(&c, o) == 0 {
            put(&mut c, o, 0x0000_00ef);
            r.push(Reloc { offset: o as u32, name: "__zust_trap".into(), kind: R_JAL, addend: 0 });
        }
    }
    // A call through the GOT (auipc rd, %got_hi(f); ld rd, %pcrel_lo(rd); jalr ra, 0(rd)) becomes a direct call
    // (auipc ra; jalr ra; nop with R_RISCV_CALL_PLT), and a GOT address load a PC-relative one (ld -> addi), as a
    // linker relaxes them. (`safe skeleton` writes no GOT relocations.)
    let mut dropped = vec![];
    for rl in r.iter_mut().filter(|rl| rl.kind == R_GOT_HI20) {
        let o = rl.offset as usize;
        let rd = (word(&c, o) >> 7) & 31;
        let j = if o + 12 <= c.len() { word(&c, o + 8) } else { 0 };
        if j & 0x7f == 0x67 && (j >> 15) & 31 == rd && (j >> 7) & 31 == 1 && j >> 20 == 0 {
            put(&mut c, o, 0x0000_0097);
            put(&mut c, o + 4, 0x0000_80e7);
            put(&mut c, o + 8, 0x0000_0013);
            rl.kind = R_CALL_PLT;
            dropped.push(o as u32 + 4);
        } else {
            let l = word(&c, o + 4);
            put(&mut c, o + 4, (l & !0x707f) | 0x13);
            rl.kind = R_PCREL_HI20;
        }
    }
    r.retain(|rl| !(rl.kind == R_PCREL_LO12_I && dropped.contains(&rl.offset)));
    (c, r)
}

/// The backend zustc calls: the x86-64 result as zust_clif gives it, and the RV64 one recorded on the side
fn backend(fb: &FunctionBuilder, zero: &[StackSlot], opt: bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    let x = zust_clif::compile(fb, zero, opt)?;
    let rv = clif_rv::compile(fb, zero, opt).map(|(c, r, t)| adapt(c, r, &t));
    RECS.lock().unwrap().push(Rec { x86: x.0.clone(), rv });
    Ok(x)
}

/// A symbol name as NoCompiler's text reads it: zustc marks its own functions with \u{1} and names some `f<N>`,
/// which an assembler reads as a register
fn sym_name(n: &str) -> String {
    match n.strip_prefix('\u{1}') {
        Some(n) => format!("zust_{n}"),
        None => n.trim_start_matches('\u{2}').to_string(),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: zust-rvspike <src.rs> <outdir>");
        std::process::exit(2);
    }
    let src = std::fs::read_to_string(&a[1]).expect("source");
    let dir = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&dir).unwrap();
    let opt = std::env::var_os("OPT").is_some();
    let opts = zustc::Options { backend: Some(backend), jobs: 1, no_cache: true, opt, ..Default::default() };
    if let Err(e) = zustc::Session::new(opts).build(&src, &dir.join("x86")) {
        eprintln!("zustc: {e:?}");
        std::process::exit(1);
    }
    // (the backend is not told a function's name: find the x86.o symbol whose bytes are the code it returned,
    // allowing for the bytes the object writer patches (relocation fields))
    let xo = std::fs::read(dir.join("x86.o")).expect("x86.o");
    let xf = object::File::parse(&*xo).unwrap();
    let mut named: Vec<(String, Vec<u8>)> = vec![];
    for s in xf.symbols() {
        if s.kind() != SymbolKind::Text || s.size() == 0 {
            continue;
        }
        let Some(sec) = s.section_index().and_then(|i| xf.section_by_index(i).ok()) else { continue };
        let off = (s.address() - sec.address()) as usize;
        named.push((s.name().unwrap().to_string(), sec.data().unwrap()[off..off + s.size() as usize].to_vec()));
    }
    let mut obj = Object::new(BinaryFormat::Elf, Architecture::Riscv64, Endianness::Little);
    obj.flags = object::FileFlags::Elf { os_abi: 0, abi_version: 0, e_flags: 0x4 }; // float ABI: double
    let text = obj.section_id(StandardSection::Text);
    let mut syms = HashMap::new();
    let mut pending = vec![];
    let (mut ok, mut failed) = (0, 0);
    for r in RECS.lock().unwrap().iter() {
        let same = |b: &Vec<u8>| b.len() == r.x86.len() && b.iter().zip(&r.x86).filter(|(x, y)| x != y).count() <= 8;
        let Some((name, _)) = named.iter().find(|(_, b)| same(b)) else { continue };
        let (code, relocs) = match &r.rv {
            Ok(v) => v,
            Err(e) => {
                failed += 1;
                eprintln!("rv64 {name}: {e}");
                continue;
            }
        };
        ok += 1;
        let off = obj.append_section_data(text, code, 4);
        let id = obj.add_symbol(Symbol { name: name.clone().into_bytes(), value: off, size: code.len() as u64, kind: SymbolKind::Text, scope: SymbolScope::Linkage, weak: false, section: SymbolSection::Section(text), flags: SymbolFlags::None });
        syms.insert(name.clone(), id);
        for rl in relocs {
            let target = match rl.name.strip_prefix("\u{7}L") {
                Some(l) => {
                    let at = off + l.parse::<u64>().unwrap();
                    let n = format!(".Lpcrel_hi{at}");
                    let id = obj.add_symbol(Symbol { name: n.clone().into_bytes(), value: at, size: 0, kind: SymbolKind::Label, scope: SymbolScope::Compilation, weak: false, section: SymbolSection::Section(text), flags: SymbolFlags::None });
                    syms.insert(n.clone(), id);
                    n
                }
                None => sym_name(&rl.name),
            };
            pending.push((off + rl.offset as u64, target, rl.kind, rl.addend));
        }
    }
    for (off, name, kind, addend) in pending {
        let id = *syms.entry(name.clone()).or_insert_with(|| obj.add_symbol(Symbol { name: name.into_bytes(), value: 0, size: 0, kind: SymbolKind::Unknown, scope: SymbolScope::Linkage, weak: false, section: SymbolSection::Undefined, flags: SymbolFlags::None }));
        obj.add_relocation(text, Relocation { offset: off, symbol: id, addend, flags: RelocationFlags::Elf { r_type: kind } }).unwrap();
    }
    std::fs::write(dir.join("rv64.o"), obj.write().unwrap()).unwrap();
    eprintln!("rv64.o: {ok} functions ({failed} failed)");
}
