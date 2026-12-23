//! `--target aarch64-unknown-linux-gnu`: the object zustc writes is AArch64's (always checked), and, where
//! qemu-aarch64 and an AArch64 C compiler are installed (`aarch64-linux-gnu-gcc`, or ZUSTC_CC_AARCH64), programs
//! built for it run as the x86-64 builds do, C structs passed by value (AAPCS64) included. Without those tools the
//! tests that run programs say so and pass. tests/compare_aarch64.sh runs every example program this way.
use std::path::{Path, PathBuf};
use std::process::Command;

const ZUSTC: &str = env!("CARGO_BIN_EXE_zustc");
const TARGET: &str = "aarch64-unknown-linux-gnu";

fn directory(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("aarch64-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cross_cc() -> String {
    std::env::var("ZUSTC_CC_AARCH64").unwrap_or_else(|_| "aarch64-linux-gnu-gcc".to_string())
}

fn have(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").output().is_ok_and(|o| o.status.success())
}

/// qemu-aarch64 and the cross C compiler, or why a test that runs programs is skipped
fn tools() -> Result<(), String> {
    for t in ["qemu-aarch64".to_string(), cross_cc()] {
        if !have(&t) {
            return Err(format!("skipped: `{t}` is not installed"));
        }
    }
    Ok(())
}

fn qemu(exe: &Path) -> std::process::Output {
    let prefix = std::env::var("QEMU_LD_PREFIX").unwrap_or_else(|_| "/usr/aarch64-linux-gnu".to_string());
    Command::new("qemu-aarch64").env("QEMU_LD_PREFIX", prefix).arg(exe).output().unwrap()
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// An ELF64 relocatable's e_machine and the types of all its RELA relocations
fn machine_and_relocs(obj: &[u8]) -> (u16, Vec<u32>) {
    assert!(obj.starts_with(b"\x7fELF\x02\x01"), "not a little-endian ELF64 object");
    let (shoff, shnum) = (u64_at(obj, 40) as usize, u16_at(obj, 60) as usize);
    let mut kinds = vec![];
    for i in 0..shnum {
        let sh = shoff + 64 * i;
        if u32::from_le_bytes(obj[sh + 4..sh + 8].try_into().unwrap()) != 4 {
            continue;
        }
        let (off, size) = (u64_at(obj, sh + 24) as usize, u64_at(obj, sh + 32) as usize);
        for e in (off..off + size).step_by(24) {
            kinds.push(u64_at(obj, e + 8) as u32);
        }
    }
    (u16_at(obj, 18), kinds)
}

const PROGRAM: &str = r#"
use std::collections::HashMap;
trait Shape { fn area(&self) -> f64; }
struct Sq(f64);
struct Circle(f64);
impl Shape for Sq { fn area(&self) -> f64 { self.0 * self.0 } }
impl Shape for Circle { fn area(&self) -> f64 { 3.0 * self.0 * self.0 } }
static GREETING: &str = "hello";
fn main() {
    let shapes: Vec<Box<dyn Shape>> = vec![Box::new(Sq(2.0)), Box::new(Circle(1.5))];
    let total: f64 = shapes.iter().map(|s| s.area()).sum();
    let mut counts: HashMap<char, usize> = HashMap::new();
    for c in "abracadabra".chars() {
        *counts.entry(c).or_insert(0) += 1;
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort();
    println!("{GREETING} {total:.2} {v:?} {}", i128::MAX / 3);
    let r: Result<u8, _> = "300".parse::<u8>();
    println!("{:?}", r.is_err());
    let xs = [3u32, 1, 2];
    let i = xs.len() + std::env::args().count() + 1;
    println!("{}", xs[i]);
}
"#;

const PROGRAM_STDOUT: &str = "hello 10.75 [('a', 5), ('b', 2), ('c', 1), ('d', 1), ('r', 2)] 56713727820156410577229101238628035242\ntrue\n";

/// The object is an AArch64 ELF one, with AArch64's relocation types only (no tools needed: the link is a command
/// that does nothing)
#[test]
fn aarch64_objects_are_aarch64_elf() {
    let dir = directory("object");
    let src = dir.join("p.rs");
    std::fs::write(&src, PROGRAM).unwrap();
    let exe = dir.join("p");
    let r = Command::new(ZUSTC).env("ZUSTC_CC_AARCH64", "true").args(["--target", TARGET, "--no-cache", "--keep-obj"]).arg(&src).arg("-o").arg(&exe).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let (machine, kinds) = machine_and_relocs(&std::fs::read(exe.with_extension("o")).unwrap());
    assert_eq!(machine, 183, "EM_AARCH64");
    assert!(!kinds.is_empty());
    // (CALL26, ADR_PREL_PG_HI21, ADD_ABS_LO12_NC, ADR_GOT_PAGE, LD64_GOT_LO12_NC, ABS64)
    for k in &kinds {
        assert!([283, 275, 277, 311, 312, 257].contains(k), "relocation type {k} is not one of AArch64's that zustc writes");
    }
    // (the minclif backend writes x86-64 alone: refused for this target)
    let r = Command::new(ZUSTC).args(["--target", TARGET, "--backend=minclif", "--no-cache"]).arg(&src).arg("-o").arg(&exe).output().unwrap();
    assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("x86-64 only"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The library's Session refuses the target with its default backend, minclif, which writes x86-64 code alone (the
/// CLI refuses `--backend=minclif` for it: aarch64_objects_are_aarch64_elf)
#[test]
fn session_refuses_minclif_for_aarch64() {
    let dir = directory("session");
    let opts = zustc::Options { target: zustc::target::Target::Aarch64Linux, no_cache: true, ..zustc::Options::default() };
    let e = zustc::Session::new(opts).build(PROGRAM, &dir.join("p")).err().expect("minclif must refuse aarch64");
    assert!(e.contains("x86-64 only"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program with trait objects, a HashMap, formatting, i128 and a panic runs under qemu as on x86-64: its panic's
/// message and location come from the trap table, through the SIGILL handler, on AArch64 too
#[test]
fn aarch64_program_runs_under_qemu() {
    if let Err(why) = tools() {
        eprintln!("{why}");
        return;
    }
    let dir = directory("run");
    let src = dir.join("p.rs");
    std::fs::write(&src, PROGRAM).unwrap();
    let exe = dir.join("p");
    let r = Command::new(ZUSTC).args(["--target", TARGET, "--no-cache"]).arg(&src).arg("-o").arg(&exe).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = qemu(&exe);
    assert_eq!(String::from_utf8_lossy(&out.stdout), PROGRAM_STDOUT);
    assert_eq!(out.status.code(), Some(101));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("panicked at") && stderr.contains("index out of bounds: the len is 3 but the index is 5"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

const CABI_C: &str = r#"
typedef struct { double x, y; } P2d;
typedef struct { float a, b, c, d; } P4f;
typedef struct { long a; double b; } Mix;
typedef struct { int a; char b; } Small;
typedef struct { float a, b, c; } P3f;
P2d p2d_scale(P2d p, double k) { P2d r = { p.x * k, p.y * k }; return r; }
P4f p4f_rev(P4f p) { P4f r = { p.d, p.c, p.b, p.a }; return r; }
Mix mix_swap(Mix m, int bump) { Mix r = { (long)m.b + bump, (double)m.a }; return r; }
Small small_inc(Small s) { Small r = { s.a + 1, (char)(s.b + 1) }; return r; }
Small (*small_callback(void))(Small) { return small_inc; }
double p3f_sum(P3f p, P2d q) { return p.a + p.b + p.c + q.x + q.y; }
typedef union { double a; double b; } Ud;
Ud ud_half(Ud u) { Ud r; r.a = u.b / 2; return r; }
double six_p2d(double a, double b, double c, double d, double e, double f, P2d p) { return a + b + c + d + e + f + p.x * p.y; }
long nine_p2d(long a, long b, long c, long d, long e, long f, long g, long h, long i, P2d p) { return a + b + c + d + e + f + g + h + i + (long)(p.x * p.y); }
"#;

const CABI_RS: &str = r#"
#[repr(C)] #[derive(Clone, Copy, Debug)] struct P2d { x: f64, y: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct P4f { a: f32, b: f32, c: f32, d: f32 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct Mix { a: i64, b: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct Small { a: i32, b: u8 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct P3f { a: f32, b: f32, c: f32 }
#[repr(C)] #[derive(Clone, Copy)] union Ud { a: f64, b: f64 }
#[link(name = "cabi")]
unsafe extern "C" {
    fn p2d_scale(p: P2d, k: f64) -> P2d;
    fn p4f_rev(p: P4f) -> P4f;
    fn mix_swap(m: Mix, bump: i32) -> Mix;
    fn small_inc(s: Small) -> Small;
    fn small_callback() -> unsafe extern "C" fn(Small) -> Small;
    fn p3f_sum(p: P3f, q: P2d) -> f64;
    fn ud_half(u: Ud) -> Ud;
    fn six_p2d(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, p: P2d) -> f64;
    fn nine_p2d(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i64, p: P2d) -> i64;
}
fn invoke<T>(f: unsafe extern "C" fn(T, f64) -> T, value: T, scale: f64) -> T {
    unsafe { f(value, scale) }
}

fn main() {
    unsafe {
        println!("{:?}", p2d_scale(P2d { x: 1.5, y: -2.0 }, 3.0));
        println!("{:?}", p4f_rev(P4f { a: 1.0, b: 2.0, c: 3.0, d: 4.0 }));
        println!("{:?}", mix_swap(Mix { a: 7, b: 9.75 }, 100));
        println!("{:?}", small_inc(Small { a: 41, b: 9 }));
        println!("{}", p3f_sum(P3f { a: 0.5, b: 0.25, c: 0.125 }, P2d { x: 10.0, y: 20.0 }));
        println!("{}", ud_half(Ud { a: 9.0 }).b);
        println!("{}", six_p2d(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, P2d { x: 0.5, y: 4.0 }));
        // (the general registers used up by scalars: a struct of doubles still goes in FP registers)
        println!("{}", nine_p2d(1, 2, 3, 4, 5, 6, 7, 8, 9, P2d { x: 2.0, y: 50.0 }));

        let scaled = invoke(p2d_scale, P2d { x: 1.5, y: -2.0 }, 3.0);
        assert_eq!(scaled.x, 4.5);
        assert_eq!(scaled.y, -6.0);
        let swap: unsafe extern "C" fn(Mix, i32) -> Mix = mix_swap;
        let mixed = swap(Mix { a: 7, b: 9.75 }, 100);
        assert_eq!(mixed.a, 109);
        assert_eq!(mixed.b, 7.0);
        let callback = small_callback();
        let incremented = callback(Small { a: 41, b: 9 });
        assert_eq!(incremented.a, 42);
        assert_eq!(incremented.b, 10);
    }
}
"#;

const CABI_STDOUT: &str = "P2d { x: 4.5, y: -6.0 }\nP4f { a: 4.0, b: 3.0, c: 2.0, d: 1.0 }\nMix { a: 109, b: 7.0 }\nSmall { a: 42, b: 10 }\n30.875\n4.5\n23\n145\n";

/// Builds CABI_RS against CABI_C compiled by cc for target (None: the host), and gives the program's stdout
fn cabi(dir: &Path, cc: &str, target: Option<&str>) -> String {
    let lib = dir.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(dir.join("cabi.c"), CABI_C).unwrap();
    std::fs::write(dir.join("cabi.rs"), CABI_RS).unwrap();
    let o = Command::new(cc).args(["-c", "-O1"]).arg(dir.join("cabi.c")).arg("-o").arg(lib.join("cabi.o")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let a = Command::new("ar").arg("rcs").arg(lib.join("libcabi.a")).arg(lib.join("cabi.o")).output().unwrap();
    assert!(a.status.success());
    let exe = dir.join("cabi");
    let mut z = Command::new(ZUSTC);
    z.args(["--no-cache", "-L"]).arg(&lib).arg(dir.join("cabi.rs")).arg("-o").arg(&exe);
    if let Some(t) = target {
        z.args(["--target", t]);
    }
    let r = z.output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = if target.is_some() { qemu(&exe) } else { Command::new(&exe).output().unwrap() };
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// Seven doubles leave one FP register. The two-double aggregate must
/// travel entirely on the stack on SysV. AArch64 still rejects the call.
#[test]
fn c_struct_past_the_registers() {
    let dir = directory("cabi-spill");
    let src = dir.join("s.rs");
    std::fs::write(&src, r#"
#[repr(C)] #[derive(Clone, Copy)] struct P2d { x: f64, y: f64 }
unsafe extern "C" { fn seven_p2d(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, p: P2d) -> f64; }
fn main() { println!("{}", unsafe { seven_p2d(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, P2d { x: 1.0, y: 2.0 }) }); }
"#).unwrap();
    let r = Command::new(ZUSTC).env("ZUSTC_CC_AARCH64", "true").args(["--no-cache", "--target", TARGET])
        .arg(&src).arg("-o").arg(dir.join("arm")).output().unwrap();
    assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("argument registers are used up"),
        "{}", String::from_utf8_lossy(&r.stderr));

    #[cfg(target_arch = "x86_64")]
    {
        std::fs::write(dir.join("seven.c"), r#"
struct P2d { double x, y; };
double seven_p2d(double a, double b, double c, double d, double e, double f, double g, struct P2d p) {
    return a + b + c + d + e + f + g + p.x + 3 * p.y;
}
"#).unwrap();
        assert!(Command::new("cc").current_dir(&dir).args(["-c", "seven.c"]).status().unwrap().success());
        assert!(Command::new("ar").current_dir(&dir).args(["rcs", "libseven.a", "seven.o"]).status().unwrap().success());
        let linked = std::fs::read_to_string(&src).unwrap().replace("unsafe extern", "#[link(name = \"seven\", kind = \"static\")] unsafe extern");
        std::fs::write(&src, linked).unwrap();
        let exe = dir.join("s");
        let r = Command::new(ZUSTC).arg("--no-cache").arg("-L").arg(&dir)
            .arg(&src).arg("-o").arg(&exe).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let output = Command::new(&exe).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"35\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// C structs by value, x86-64's SysV classes (the host)
#[test]
fn c_structs_by_value_x86_64() {
    let dir = directory("cabi-x86");
    assert_eq!(cabi(&dir, "cc", None), CABI_STDOUT);
    let _ = std::fs::remove_dir_all(&dir);
}

/// C structs by value, AAPCS64's: HFAs of floats and of doubles one member per FP register, other structs of up to
/// 16 bytes in general registers (a struct of a long and a double too, which SysV splits between the two kinds)
#[test]
fn c_structs_by_value_aarch64() {
    if let Err(why) = tools() {
        eprintln!("{why}");
        return;
    }
    let dir = directory("cabi-a64");
    assert_eq!(cabi(&dir, &cross_cc(), Some(TARGET)), CABI_STDOUT);
    let _ = std::fs::remove_dir_all(&dir);
}
