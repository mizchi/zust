//! Builds a program with zustc and, beside the x86-64 output, compiles each function's minclif recording with
//! Cranelift for AArch64 or riscv64 (the backend copied by build.rs), into one ELF relocatable object that
//! NoCompiler's `safe skeleton` reads. zustc's own build is unchanged: that code is a second lowering of the same
//! recording.
//!
//! usage: zust-ncspike <aarch64|riscv64> <src.rs> <outdir>
//!   (writes <outdir>/x86, x86.o and <target>.o; OPT=1 for -O)

mod clif_rv {
    include!(concat!(env!("OUT_DIR"), "/clif_rv.rs"));
}

use minclif::{FunctionBuilder, Reloc, StackSlot};
use object::write::{Object, Relocation, StandardSection, Symbol, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, Object as _, ObjectSection as _, ObjectSymbol as _};
use object::{RelocationFlags, SymbolFlags, SymbolKind, SymbolScope};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static TARGET: OnceLock<&'static str> = OnceLock::new();

/// The Cranelift ISA the copied backend compiles for
pub fn isa_name() -> &'static str {
    TARGET.get().expect("target not set")
}

fn aarch64() -> bool {
    isa_name() == "aarch64"
}

// ELF RISC-V relocation kinds
const R_JAL: u32 = 17;
const R_CALL_PLT: u32 = 19;
const R_GOT_HI20: u32 = 20;
const R_PCREL_HI20: u32 = 23;
const R_PCREL_LO12_I: u32 = 24;
// ELF AArch64 relocation kinds
const R_A64_ADR_PREL_PG_HI21: u32 = 275;
const R_A64_ADD_ABS_LO12_NC: u32 = 277;
const R_A64_CALL26: u32 = 283;
const R_A64_ADR_GOT_PAGE: u32 = 311;
const R_A64_LD64_GOT_LO12_NC: u32 = 312;

/// An eight-byte x86 NOP carries the record index in its displacement.
const RECORD_NOP: [u8; 4] = [0x0f, 0x1f, 0x84, 0x00];

/// One function as the backend saw it: the length of its tagged x86-64 code, and its code for the target
struct Rec {
    x86_len: usize,
    rv: Result<(Vec<u8>, Vec<Reloc>), String>,
}
static RECS: Mutex<Vec<Rec>> = Mutex::new(vec![]);

fn record_index(code: &[u8]) -> Option<usize> {
    let trailer = code.get(code.len().checked_sub(8)?..)?;
    let (opcode, index) = trailer.split_at(RECORD_NOP.len());
    (opcode == RECORD_NOP).then(|| u32::from_le_bytes(index.try_into().unwrap()) as usize)
}

fn word(c: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(c[o..o + 4].try_into().unwrap())
}

fn put(c: &mut [u8], o: usize, w: u32) {
    c[o..o + 4].copy_from_slice(&w.to_le_bytes());
}

/// What NoCompiler's AArch64 profile needs that Cranelift writes otherwise (as adapt_rv64 for RV64)
fn adapt_a64(mut c: Vec<u8>, mut r: Vec<Reloc>, traps: &[(u32, u8)]) -> (Vec<u8>, Vec<Reloc>) {
    // A trap (`udf #code`) becomes `bl __zust_trap`, a call that does not return
    for &(o, _) in traps {
        let o = o as usize;
        if word(&c, o) >> 16 == 0 {
            put(&mut c, o, 0x9400_0000);
            r.push(Reloc { offset: o as u32, name: "__zust_trap".into(), kind: R_A64_CALL26, addend: 0 });
        }
    }
    // A call through the GOT (adrp xN, :got:f; ldr xN, [xN, :got_lo12:f]; ..; blr xN) becomes `nop; nop; ..; bl f`
    // when the instructions between have no 5-bit register field that could be xN (a conservative test), and a GOT
    // address load a PC-relative one (ldr -> add xN, xN, :lo12:f), as a linker relaxes them
    let mut dropped = vec![];
    for rl in r.iter_mut().filter(|rl| rl.kind == R_A64_ADR_GOT_PAGE) {
        let o = rl.offset as usize;
        let rd = word(&c, o) & 31;
        let mut call = None;
        for k in (o + 8..(o + 40).min(c.len())).step_by(4) {
            let w = word(&c, k);
            if w == 0xd63f_0000 | (rd << 5) {
                call = Some(k);
                break;
            }
            if [0, 5, 10, 16].iter().any(|&sh| (w >> sh) & 31 == rd) {
                break;
            }
        }
        if let Some(k) = call {
            put(&mut c, o, 0xd503_201f);
            put(&mut c, o + 4, 0xd503_201f);
            put(&mut c, k, 0x9400_0000);
            rl.kind = R_A64_CALL26;
            rl.offset = k as u32;
            dropped.push(o as u32 + 4);
        } else {
            put(&mut c, o + 4, 0x9100_0000 | (rd << 5) | rd);
            rl.kind = R_A64_ADR_PREL_PG_HI21;
        }
    }
    r.retain(|rl| !(rl.kind == R_A64_LD64_GOT_LO12_NC && dropped.contains(&rl.offset)));
    for rl in r.iter_mut().filter(|rl| rl.kind == R_A64_LD64_GOT_LO12_NC) {
        rl.kind = R_A64_ADD_ABS_LO12_NC;
    }
    (c, r)
}

/// What NoCompiler's RV64 subset needs that Cranelift writes otherwise
fn adapt_rv64(mut c: Vec<u8>, mut r: Vec<Reloc>, traps: &[(u32, u8)]) -> (Vec<u8>, Vec<Reloc>) {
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
    // With instructions between the ld and the jalr, as on AArch64: `nop; nop; ..; jal ra, f` when none of them
    // branches or has a 5-bit register field that could be rd (a conservative test)
    let mut dropped = vec![];
    for rl in r.iter_mut().filter(|rl| rl.kind == R_GOT_HI20) {
        let o = rl.offset as usize;
        let rd = (word(&c, o) >> 7) & 31;
        let is_call = |j: u32| j & 0x7f == 0x67 && (j >> 15) & 31 == rd && (j >> 7) & 31 == 1 && j >> 20 == 0;
        let mut call = None;
        for k in (o + 8..(o + 40).min(c.len())).step_by(4) {
            let w = word(&c, k);
            if is_call(w) {
                call = Some(k);
                break;
            }
            if [0x63, 0x67, 0x6f].contains(&(w & 0x7f)) || [7, 15, 20].iter().any(|&sh| (w >> sh) & 31 == rd) {
                break;
            }
        }
        if call == Some(o + 8) {
            put(&mut c, o, 0x0000_0097);
            put(&mut c, o + 4, 0x0000_80e7);
            put(&mut c, o + 8, 0x0000_0013);
            rl.kind = R_CALL_PLT;
            dropped.push(o as u32 + 4);
        } else if let Some(k) = call {
            put(&mut c, o, 0x0000_0013);
            put(&mut c, o + 4, 0x0000_0013);
            put(&mut c, k, 0x0000_00ef);
            rl.kind = R_JAL;
            rl.offset = k as u32;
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

/// Lower the same recording twice and tag the x86 result so its ELF symbol identifies the target's code.
fn backend(fb: &FunctionBuilder, zero: &[StackSlot], opt: bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    let mut x = zust_clif::compile(fb, zero, opt)?;
    let rv = clif_rv::compile(fb, zero, opt).map(|(c, r, t)| if aarch64() { adapt_a64(c, r, &t) } else { adapt_rv64(c, r, &t) });
    let mut records = RECS.lock().unwrap();
    let index = u32::try_from(records.len()).map_err(|_| "too many function recordings")?;
    x.0.extend_from_slice(&RECORD_NOP);
    x.0.extend_from_slice(&index.to_le_bytes());
    records.push(Rec { x86_len: x.0.len(), rv });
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
    if a.len() != 4 || !["aarch64", "riscv64"].contains(&a[1].as_str()) {
        eprintln!("usage: zust-ncspike <aarch64|riscv64> <src.rs> <outdir>");
        std::process::exit(2);
    }
    TARGET.set(if a[1] == "aarch64" { "aarch64" } else { "riscv64" }).unwrap();
    let src = std::fs::read_to_string(&a[2]).expect("source");
    let dir = std::path::PathBuf::from(&a[3]);
    std::fs::create_dir_all(&dir).unwrap();
    let opt = std::env::var_os("OPT").is_some();
    let opts = zustc::Options { backend: Some(backend), jobs: 1, no_cache: true, opt, ..Default::default() };
    if let Err(e) = zustc::Session::new(opts).build(&src, &dir.join("x86")) {
        eprintln!("zustc: {e:?}");
        std::process::exit(1);
    }
    let xo = std::fs::read(dir.join("x86.o")).expect("x86.o");
    let xf = object::File::parse(&*xo).unwrap();
    let records = RECS.lock().unwrap();
    let mut names = vec![None; records.len()];
    for symbol in xf.symbols().filter(|symbol| symbol.kind() == SymbolKind::Text && symbol.size() != 0) {
        let Some(section) = symbol.section_index().and_then(|i| xf.section_by_index(i).ok()) else { continue };
        let offset = (symbol.address() - section.address()) as usize;
        let code = &section.data().unwrap()[offset..offset + symbol.size() as usize];
        let Some(index) = record_index(code) else { continue };
        let name = symbol.name().unwrap();
        assert!(records.get(index).is_some_and(|record| record.x86_len == code.len()), "invalid recording for {name}");
        assert!(names[index].replace(name.to_string()).is_none(), "multiple x86 symbols for recording {index}");
    }
    let arch = if aarch64() { Architecture::Aarch64 } else { Architecture::Riscv64 };
    let mut obj = Object::new(BinaryFormat::Elf, arch, Endianness::Little);
    if !aarch64() {
        obj.flags = object::FileFlags::Elf { os_abi: 0, abi_version: 0, e_flags: 0x4 }; // float ABI: double
    }
    let text = obj.section_id(StandardSection::Text);
    let mut syms = HashMap::new();
    let mut pending = vec![];
    let (mut ok, mut failed) = (0, 0);
    for (record, name) in records.iter().zip(names) {
        let Some(name) = name else { continue };
        let (code, relocs) = match &record.rv {
            Ok(v) => v,
            Err(e) => {
                failed += 1;
                eprintln!("{} {name}: {e}", isa_name());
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
    let file = format!("{}.o", isa_name());
    std::fs::write(dir.join(&file), obj.write().unwrap()).unwrap();
    eprintln!("{file}: {ok} functions ({failed} failed)");
}
