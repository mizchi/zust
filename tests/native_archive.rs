use std::path::{Path, PathBuf};
use std::process::Command;

const ZUSTC: &str = env!("CARGO_BIN_EXE_zustc");

fn directory(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("native-archive-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn standalone_library_links_as_a_native_archive() {
    let dir = directory("library");
    let src = dir.join("library.rs");
    let archive = dir.join("library.rlib");
    std::fs::write(&src, r#"
#![cfg_attr(native_archive, crate_type = "rlib")]

fn helper(value: i32) -> i32 { value * 2 }

#[unsafe(no_mangle)]
pub extern "C" fn scaled(value: i32) -> i32 { helper(value) + 1 }

fn main() { assert_eq!(scaled(3), 7); }

#[test]
fn smoke() { main(); }
"#).unwrap();
    let build = |out: &Path, flags: &[&str]| {
        let result = Command::new(ZUSTC)
            .args(["--edition=2024", "--no-cache"]).args(flags).arg(&src).arg("-o").arg(out).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    };
    build(&archive, &["--cfg", "native_archive"]);
    assert!(std::fs::read(&archive).unwrap().starts_with(b"!<arch>\n"));

    let caller = dir.join("caller.c");
    let exe = dir.join("caller");
    std::fs::write(&caller, "extern int scaled(int);\nint main(void) { return scaled(20) != 41; }\n").unwrap();
    let link = Command::new("cc").arg(&caller).arg(&archive).arg("-o").arg(&exe).output().unwrap();
    assert!(link.status.success(), "{}", String::from_utf8_lossy(&link.stderr));
    assert!(Command::new(&exe).status().unwrap().success());

    let harness = dir.join("harness");
    build(&harness, &["--cfg", "native_archive", "--test"]);
    let result = Command::new(&harness).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout).contains("test smoke ... ok"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_archives_keep_panic_tables_private() {
    let dir = directory("panic");
    let mut archives = Vec::new();
    for (name, value) in [("first", 10), ("second", 20)] {
        let src = dir.join(format!("{name}.rs"));
        let archive = dir.join(format!("{name}.a"));
        std::fs::write(&src, format!(r#"
#![crate_type = "staticlib"]
#[no_mangle]
pub extern "C" fn {name}(i: usize) -> i32 {{ [{value}, {value} + 1][i] }}
"#)).unwrap();
        let result = Command::new(ZUSTC).arg("--no-cache").arg(&src).arg("-o").arg(&archive).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        archives.push(archive);
    }
    let caller = dir.join("caller.c");
    let exe = dir.join("caller");
    std::fs::write(&caller, r#"
#include <stddef.h>
extern int first(size_t);
extern int second(size_t);
int main(void) { return first(0) + second(1) != 31; }
"#).unwrap();
    let link = Command::new("cc").arg(&caller).args(&archives).arg("-o").arg(&exe).output().unwrap();
    assert!(link.status.success(), "{}", String::from_utf8_lossy(&link.stderr));
    assert!(Command::new(&exe).status().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rebuilding_to_the_same_path_can_change_the_output_kind() {
    let dir = directory("output");
    let src = dir.join("input.rs");
    let out = dir.join("output");
    let body = "#[no_mangle] pub extern \"C\" fn main() -> i32 { 0 }\n";
    let build = |attrs: &str| {
        std::fs::write(&src, format!("{attrs}{body}")).unwrap();
        let result = Command::new(ZUSTC).args(["--no-cache", "--keep-obj"]).arg(&src).arg("-o").arg(&out).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    };
    build("");
    assert!(Command::new(&out).status().unwrap().success());
    let obj = std::fs::read(out.with_extension("o")).unwrap();
    build("#![crate_type = \"staticlib\"]\n");
    assert_eq!(obj, std::fs::read(out.with_extension("o")).unwrap());
    assert!(std::fs::read(&out).unwrap().starts_with(b"!<arch>\n"));
    build("");
    assert!(Command::new(&out).status().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// C structs of more than 16 bytes passed to an extern fn by value: in memory on the stack in the SysV x86-64 ABI (in
/// order, after the arguments that go in registers), by a pointer to a copy in AAPCS64. clang-sys's `CXCursor` (32
/// bytes) is passed so to libclang's functions
#[test]
fn extern_c_structs_larger_than_16_bytes_pass_by_value() {
    let dir = directory("bigstruct");
    std::fs::write(dir.join("big.c"), r#"
#include <stdint.h>
typedef struct { int kind; int xdata; const void *data[3]; } Cursor;
typedef struct { double a, b; } Pair;
typedef struct { int64_t a, b; } Two;
typedef struct { char s[20]; } Odd;
int64_t cur_sum(Cursor c, int x) { return c.kind * 1000 + c.xdata * 100 + (int64_t)(intptr_t)c.data[2] + x; }
int64_t two_cursors(Cursor a, Cursor b, int64_t k) { return (a.kind - b.kind) * 10 + (int64_t)(intptr_t)a.data[1] * k + (int64_t)(intptr_t)b.data[0]; }
double mixed(double f, Cursor c, Pair p, int i, double g) { return f + p.a * 10 + p.b * 100 + c.kind * 1000 + i * 10000 + g * 100000; }
int64_t many(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, Two t, int64_t f, Cursor cu, int64_t g) {
  return a + b*2 + c*3 + d*4 + e*5 + t.a*6 + t.b*7 + f*8 + cu.kind*9 + (int64_t)(intptr_t)cu.data[2]*10 + g*11;
}
int odd_len(Odd o, int z) { int n = 0; while (n < 20 && o.s[n]) n++; return n * 10 + z; }
double seven_pair(double a, double b, double c, double d, double e, double f, double g, Pair p, double h) {
  return a + b*2 + c*3 + d*4 + e*5 + f*6 + g*7 + p.a*100 + p.b*1000 + h*10000;
}
Cursor make_cursor(int k) { Cursor c = { k, k * 2, { (void*)1, (void*)2, (void*)(intptr_t)(k * 3) } }; return c; }
"#).unwrap();
    let object = dir.join("big.o");
    let compile = Command::new("cc").arg("-c").arg(dir.join("big.c")).arg("-o").arg(&object).output().unwrap();
    assert!(compile.status.success(), "{}", String::from_utf8_lossy(&compile.stderr));
    let archive = Command::new("ar").arg("rcs").arg(dir.join("libbig.a")).arg(&object).output().unwrap();
    assert!(archive.status.success(), "{}", String::from_utf8_lossy(&archive.stderr));
    let src = dir.join("big.rs");
    std::fs::write(&src, r#"
use std::os::raw::{c_int, c_void};
#[repr(C)] #[derive(Copy, Clone)] pub struct Cursor { kind: c_int, xdata: c_int, data: [*const c_void; 3] }
#[repr(C)] #[derive(Copy, Clone)] pub struct Pair { a: f64, b: f64 }
#[repr(C)] #[derive(Copy, Clone)] pub struct Two { a: i64, b: i64 }
#[repr(C)] #[derive(Copy, Clone)] pub struct Odd { s: [u8; 20] }
#[link(name = "big")]
unsafe extern "C" {
    fn cur_sum(c: Cursor, x: c_int) -> i64;
    fn two_cursors(a: Cursor, b: Cursor, k: i64) -> i64;
    fn mixed(f: f64, c: Cursor, p: Pair, i: c_int, g: f64) -> f64;
    fn many(a: i64, b: i64, c: i64, d: i64, e: i64, t: Two, f: i64, cu: Cursor, g: i64) -> i64;
    fn odd_len(o: Odd, z: c_int) -> c_int;
    fn make_cursor(k: c_int) -> Cursor;
    fn seven_pair(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, p: Pair, h: f64) -> f64;
}
fn main() {
    let c = Cursor { kind: 3, xdata: 4, data: [1 as *const c_void, 7 as *const c_void, 9 as *const c_void] };
    let d = unsafe { make_cursor(5) };
    let ptr: unsafe extern "C" fn(Cursor, c_int) -> i64 = cur_sum;
    let mut o = Odd { s: [0; 20] };
    o.s[..5].copy_from_slice(b"hello");
    unsafe {
        println!("{}", cur_sum(c, 5));
        println!("{}", ptr(d, 1));
        println!("{}", two_cursors(c, d, 3));
        println!("{}", mixed(1.5, c, Pair { a: 2.0, b: 3.0 }, 4, 0.5));
        println!("{}", many(1, 2, 3, 4, 5, Two { a: 6, b: 7 }, 8, d, 9));
        println!("{}", odd_len(o, 2));
        println!("{}", seven_pair(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, Pair { a: 1.0, b: 2.0 }, 0.5));
    }
}
"#).unwrap();
    for flags in [&[][..], &["-O"][..]] {
        let exe = dir.join("big");
        let result = Command::new(ZUSTC).args(["--edition=2024", "--no-cache", "-L"]).arg(&dir).args(flags).arg(&src).arg("-o").arg(&exe)
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let run = Command::new(&exe).output().unwrap();
        assert!(run.status.success());
        assert_eq!(String::from_utf8_lossy(&run.stdout), "3414\n6016\n2\n93321.5\n498\n52\n7240\n", "{flags:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}


/// C calls back the program's `extern "C"` fns that take C structs by value: in registers, in memory, past the
/// registers (bindgen's `visit_children::<Visitor>` given to clang's `clang_visitChildren`); and the program calls
/// them too, directly and through a pointer
#[test]
#[cfg(target_arch = "x86_64")]
fn c_calls_back_extern_c_fns_taking_structs_by_value() {
    let dir = directory("callback");
    std::fs::write(dir.join("cb.c"), r#"#include <stdint.h>
typedef struct { int kind; int xdata; const void *data[3]; } Cursor;
typedef struct { double a, b; } Pair;
typedef struct { int64_t a; double b; } Mixed;
typedef struct { float x, y, z; } F3;
typedef struct { int64_t a, b; } Two;
typedef struct { uint32_t value; } Word;
typedef struct { uint32_t a, b; } Words;
typedef struct { float a, b; } Floats;
int visit_words(Words (*f)(Word, Word, uint32_t)) {
  Words r = f((Word){10}, (Word){44}, 7);
  return r.a + 2 * r.b;
}
float visit_floats(Floats (*f)(Word)) {
  Floats r = f((Word){12});
  return r.a + 2 * r.b;
}
typedef int (*Visitor)(Cursor c, Cursor parent, void *data);
int visit(int n, Visitor v, void *data) {
  int r = 0;
  for (int i = 0; i < n; i++) {
    Cursor c = { i, i * 2, { 0, 0, (void*)(intptr_t)(i * 3) } };
    Cursor p = { 100 + i, 7, { (void*)5, 0, 0 } };
    r = r * 10 + v(c, p, data);
  }
  return r;
}
double regs(double (*f)(Pair, Mixed, F3, int), int k) {
  Pair p = { 1.5, 2.25 }; Mixed m = { 40, 0.5 }; F3 t = { 1.0f, 2.0f, 4.0f };
  return f(p, m, t, k);
}
int64_t spill(int64_t (*f)(int64_t, int64_t, int64_t, int64_t, int64_t, Two, int64_t, Cursor, double, int64_t)) {
  Two t = { 6, 7 }; Cursor c = { 9, 1, { 0, 0, (void*)10 } };
  return f(1, 2, 3, 4, 5, t, 8, c, 0.25, 11);
}
double floats(double (*f)(double, double, double, double, double, double, double, Pair, double, float)) {
  Pair p = { 100, 1000 };
  return f(1, 2, 3, 4, 5, 6, 7, p, 0.5, 0.25f);
}
"#).unwrap();
    let object = dir.join("cb.o");
    let compile = Command::new("cc").arg("-c").arg(dir.join("cb.c")).arg("-o").arg(&object).output().unwrap();
    assert!(compile.status.success(), "{}", String::from_utf8_lossy(&compile.stderr));
    let archive = Command::new("ar").arg("rcs").arg(dir.join("libcb.a")).arg(&object).output().unwrap();
    assert!(archive.status.success(), "{}", String::from_utf8_lossy(&archive.stderr));
    let src = dir.join("cb.rs");
    std::fs::write(&src, r#"use std::os::raw::{c_int, c_void};
#[repr(C)] #[derive(Copy, Clone)] pub struct Cursor { kind: c_int, xdata: c_int, data: [*const c_void; 3] }
#[repr(C)] #[derive(Copy, Clone)] pub struct Pair { a: f64, b: f64 }
#[repr(C)] #[derive(Copy, Clone)] pub struct Mixed { a: i64, b: f64 }
#[repr(C)] #[derive(Copy, Clone)] pub struct F3 { x: f32, y: f32, z: f32 }
#[repr(C)] #[derive(Copy, Clone)] pub struct Two { a: i64, b: i64 }
#[repr(transparent)] #[derive(Copy, Clone)] pub struct Word(u32);
#[repr(C)] pub struct Return<T> { empty: (), a: T, b: T, marker: () }
extern "C" fn on_words(a: Word, b: Word, _: (), x: u32) -> Return<u32> {
    Return { empty: (), a: a.0 + x, b: b.0 - x, marker: () }
}
extern "C" fn return_floats(x: Word) -> Return<f32> {
    Return { empty: (), a: x.0 as f32 + 0.5, b: 2.25, marker: () }
}
#[link(name = "cb")]
unsafe extern "C" {
    fn visit_words(f: extern "C" fn(Word, Word, (), u32) -> Return<u32>) -> c_int;
    fn visit_floats(f: extern "C" fn(Word) -> Return<f32>) -> f32;
    fn visit(n: c_int, v: extern "C" fn(Cursor, Cursor, *mut c_void) -> c_int, data: *mut c_void) -> c_int;
    fn regs(f: extern "C" fn(Pair, Mixed, F3, c_int) -> f64, k: c_int) -> f64;
    fn spill(f: extern "C" fn(i64, i64, i64, i64, i64, Two, i64, Cursor, f64, i64) -> i64) -> i64;
    fn floats(f: extern "C" fn(f64, f64, f64, f64, f64, f64, f64, Pair, f64, f32) -> f64) -> f64;
}
extern "C" fn visit_children<V: FnMut(Cursor) -> c_int>(cur: Cursor, parent: Cursor, data: *mut c_void) -> c_int {
    let f: &mut V = unsafe { &mut *(data as *mut V) };
    f(cur) + (parent.kind - 100 - cur.kind) + (parent.data[0] as usize as c_int - 5)
}
extern "C" fn on_regs(p: Pair, m: Mixed, t: F3, k: c_int) -> f64 {
    p.a + p.b * 10.0 + m.a as f64 * 100.0 + m.b * 1000.0 + (t.x + t.y * 2.0 + t.z * 4.0) as f64 * 10000.0 + k as f64
}
extern "C" fn on_spill(a: i64, b: i64, c: i64, d: i64, e: i64, t: Two, f: i64, cu: Cursor, g: f64, h: i64) -> i64 {
    a + b * 2 + c * 3 + d * 4 + e * 5 + t.a * 6 + t.b * 7 + f * 8 + cu.kind as i64 * 9 + cu.data[2] as usize as i64 * 10 + (g * 100.0) as i64 + h * 1000
}
extern "C" fn on_floats(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, p: Pair, h: f64, i: f32) -> f64 {
    a + b * 2.0 + c * 3.0 + d * 4.0 + e * 5.0 + f * 6.0 + g * 7.0 + p.a + p.b + h * 10000.0 + i as f64 * 100000.0
}
fn walk<V: FnMut(Cursor) -> c_int>(n: c_int, mut visitor: V) -> c_int {
    let data = &raw mut visitor;
    unsafe { visit(n, visit_children::<V>, data.cast()) }
}
fn main() {
    let mut seen = vec![];
    assert!(!(on_words as *const ()).is_null());
    let f: extern "C" fn(Word, Word, (), u32) -> Return<u32> = on_words;
    assert_eq!(f(Word(3), Word(45), (), 2).b, 43);
    assert_eq!(on_words(Word(3), Word(45), (), 2).a, 5);
    assert_eq!(unsafe { visit_words(on_words) }, 91);
    assert_eq!(unsafe { visit_floats(return_floats) }, 17.0);
    let r = walk(3, |c| { seen.push((c.kind, c.xdata, c.data[2] as usize)); c.kind + 1 });
    println!("{} {:?}", r, seen);
    println!("{}", unsafe { regs(on_regs, 3) });
    println!("{}", unsafe { spill(on_spill) });
    println!("{}", unsafe { floats(on_floats) });
    // (called from Rust too: directly and through a pointer)
    let t = Two { a: 6, b: 7 };
    let cu = Cursor { kind: 9, xdata: 1, data: [std::ptr::null(), std::ptr::null(), 10 as *const c_void] };
    println!("{}", on_spill(1, 2, 3, 4, 5, t, 8, cu, 0.25, 11));
    let p: extern "C" fn(Pair, Mixed, F3, c_int) -> f64 = on_regs;
    println!("{}", p(Pair { a: 1.5, b: 2.25 }, Mixed { a: 40, b: 0.5 }, F3 { x: 1.0, y: 2.0, z: 4.0 }, 3));
    println!("{}", on_floats(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, Pair { a: 100.0, b: 1000.0 }, 0.5, 0.25));
}
"#).unwrap();
    for flags in [&[][..], &["-O"][..]] {
        let exe = dir.join("cb");
        let result = Command::new(ZUSTC).args(["--edition=2024", "--no-cache", "-L"]).arg(&dir).args(flags).arg(&src).arg("-o").arg(&exe)
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let run = Command::new(&exe).output().unwrap();
        assert!(run.status.success());
        assert_eq!(String::from_utf8_lossy(&run.stdout), "123 [(0, 0, 0), (1, 2, 3), (2, 4, 6)]\n214527\n11410\n31240\n11410\n214527\n31240\n", "{flags:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn sysv_memory_arguments_leave_registers_for_later_scalars() {
    let dir = directory("sysv");
    std::fs::write(dir.join("byval.c"), r#"
struct Big { long x, y, z; };
struct Pair { long x, y; };
long mixed(long a, struct Big big, double b, long c) {
    return a + big.x + 2 * big.y + 3 * big.z + (long)b + c;
}
long last(long a, long b, long c, long d, long e, struct Pair p, long f, long g) {
    return a + b + c + d + e + p.x + 2 * p.y + 3 * f + 4 * g;
}
"#).unwrap();
    for (program, flags) in [
        ("cc", &["-c", "byval.c", "-o", "byval.o"][..]),
        ("ar", &["rcs", "libbyval.a", "byval.o"][..]),
    ] {
        assert!(Command::new(program).current_dir(&dir).args(flags).status().unwrap().success());
    }
    std::fs::write(dir.join("caller.rs"), r#"
#[repr(C)] struct Big { x: i64, y: i64, z: i64 }
#[repr(C)] struct Pair { x: i64, y: i64 }
#[link(name = "byval", kind = "static")]
unsafe extern "C" {
    fn mixed(a: i64, big: Big, b: f64, c: i64) -> i64;
    fn last(a: i64, b: i64, c: i64, d: i64, e: i64, p: Pair, f: i64, g: i64) -> i64;
}
#[repr(u32)] enum Answer { No = 0, Yes = 42 }
extern "C" fn answer() -> Answer { Answer::Yes }
extern "C" fn maybe(x: &u32) -> Option<&u32> { Some(x) }
fn main() {
    unsafe {
        let call: unsafe extern "C" fn(i64, Big, f64, i64) -> i64 = mixed;
        assert_eq!(call(1, Big { x: 2, y: 3, z: 4 }, 5.0, 6), 32);
        assert_eq!(last(1, 2, 3, 4, 5, Pair { x: 6, y: 7 }, 8, 9), 95);
        let f: extern "C" fn() -> u32 = std::mem::transmute(answer as extern "C" fn() -> Answer);
        let g: extern "C" fn(&u32) -> &u32 = std::mem::transmute(maybe as extern "C" fn(&u32) -> Option<&u32>);
        assert_eq!(f(), 42);
        assert_eq!(*g(&17), 17);
    }
}
"#).unwrap();
    for backend in ["minclif", "cranelift"] {
        let exe = dir.join(backend);
        let build = Command::new(ZUSTC).arg(dir.join("caller.rs"))
            .args(["--edition=2024", "--no-cache", &format!("--backend={backend}"), "-L"])
            .arg(&dir).arg("-o").arg(&exe).output().unwrap();
        assert!(build.status.success(), "{backend}: {}", String::from_utf8_lossy(&build.stderr));
        assert!(Command::new(exe).status().unwrap().success(), "{backend}");
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn sysv_variadic_callbacks_cross_both_register_limits() {
    let dir = directory("varargs");
    std::fs::write(dir.join("varargs.c"), r#"
#include <stdarg.h>
typedef long (*callback)(long, double, ...);
long invoke(callback f) {
    return f(1L, 2.0, 3L, 4L, 5L, 6L, 7L, 8L, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17L);
}
long remaining(va_list ap) {
    long x = va_arg(ap, long);
    for (int i = 9; i <= 16; ++i)
        if (va_arg(ap, double) != i) return -1;
    return x + va_arg(ap, long);
}
"#).unwrap();
    for (program, flags) in [
        ("cc", &["-c", "varargs.c", "-o", "varargs.o"][..]),
        ("ar", &["rcs", "libvarargs.a", "varargs.o"][..]),
    ] {
        assert!(Command::new(program).current_dir(&dir).args(flags).status().unwrap().success());
    }
    std::fs::write(dir.join("callback.rs"), r#"
use std::ffi::VaList;
#[link(name = "varargs", kind = "static")]
unsafe extern "C" {
    fn invoke(f: unsafe extern "C" fn(i64, f64, ...) -> i64) -> i64;
    fn remaining(args: VaList) -> i64;
}
unsafe extern "C" fn collect(first: i64, second: f64, mut args: ...) -> i64 {
    unsafe {
        let mut sum = first + second as i64;
        for i in 3..=7 {
            let x = args.next_arg::<i64>();
            assert_eq!(x, i);
            sum += x;
        }
        let copy = args.clone();
        assert_eq!(remaining(copy), 25);
        assert_eq!(args.next_arg::<i64>(), 8);
        for i in 9..=16 {
            assert_eq!(args.next_arg::<f64>(), i as f64);
        }
        sum + args.next_arg::<i64>()
    }
}
fn main() {
    unsafe { assert_eq!(invoke(collect), 45); }
}
"#).unwrap();
    for backend in ["minclif", "cranelift"] {
        let exe = dir.join(backend);
        let build = Command::new(ZUSTC).arg(dir.join("callback.rs"))
            .args(["--edition=2024", "--no-cache", "-O", &format!("--backend={backend}"), "-L"])
            .arg(&dir).arg("-o").arg(&exe).output().unwrap();
        assert!(build.status.success(), "{backend}: {}", String::from_utf8_lossy(&build.stderr));
        assert!(Command::new(exe).status().unwrap().success(), "{backend}");
    }
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn naked_entries_use_native_registers_and_preserve_symbol_relocations() {
    let dir = directory("naked");
    let src = dir.join("naked.rs");
    std::fs::write(&src, r#"
#[unsafe(naked)]
unsafe extern "C" fn delta(_: u64, _: ...) -> u64 {
    core::arch::naked_asm!("mov rax, rdi", "sub rax, rsi", "ret")
}
#[unsafe(naked)]
unsafe extern "C" fn forward(_: u64, _: ...) -> u64 {
    core::arch::naked_asm!("jmp {}", sym delta)
}
#[unsafe(naked)]
unsafe extern "win64" fn combine(_: u64, _: ...) -> u64 {
    core::arch::naked_asm!(
        "mov rax, rcx", "sub rax, rdx", "add rax, r8", "sub rax, r9",
        "add rax, [rsp + 40]", "sub rax, [rsp + 48]", "ret"
    )
}
fn main() {
    unsafe {
        assert_eq!(forward(100, 8u64), 92);
        assert_eq!(combine(100, 1u64, 2u64, 4u64, 8u64, 16u64), 89);
    }
}
"#).unwrap();
    for backend in ["minclif", "cranelift"] {
        let exe = dir.join(backend);
        let build = Command::new(ZUSTC).arg(&src)
            .args(["--edition=2024", "--no-cache", "-O", &format!("--backend={backend}"), "-o"])
            .arg(&exe).output().unwrap();
        assert!(build.status.success(), "{backend}: {}", String::from_utf8_lossy(&build.stderr));
        assert!(Command::new(exe).status().unwrap().success(), "{backend}");
    }
    for body in [".section .data", "call missing", "ret; .byte 0"] {
        std::fs::write(&src, format!(r#"
#[unsafe(naked)]
unsafe extern "C" fn f() {{ core::arch::naked_asm!("{body}") }}
fn main() {{ unsafe {{ f() }} }}
"#)).unwrap();
        let build = Command::new(ZUSTC).arg(&src).args(["--no-cache", "-o"]).arg(dir.join("bad")).output().unwrap();
        assert!(!build.status.success(), "{body}");
    }
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn accumulator_calls_use_the_selected_symbol_and_generic_instance() {
    let dir = directory("custom-abi");
    let src = dir.join("custom.rs");
    std::fs::write(&src, r#"
use std::arch::{asm, global_asm, naked_asm};
global_asm!(".global {0}", "{0}:", "sub rax, 5", "ret", sym sub_five);
unsafe extern "custom" { fn sub_five(); }
#[unsafe(naked)]
unsafe extern "C" fn constant<const N: u64>() {
    naked_asm!("mov rax, {}", "ret", const N);
}
#[unsafe(naked)]
unsafe extern "C" fn width<T>() {
    naked_asm!("mov rax, {}", "ret", const size_of::<T>());
}
fn indirect(f: unsafe extern "custom" fn(), mut n: u64) -> u64 {
    unsafe { asm!("call {}", in(reg) f, inout("rax") n); }
    n
}
fn main() {
    assert_eq!(indirect(sub_five, 14), 9);
    unsafe {
        let byte: u8;
        asm!("call {}", sym sub_five, inout("al") 8u8 => byte);
        assert_eq!(byte, 3);
        let a: u64;
        let b: u64;
        let c: usize;
        asm!("call {}", sym constant::<71>, out("rax") a);
        asm!("call {}", sym constant::<93>, out("rax") b);
        asm!("call {}", sym width::<[u64; 3]>, out("rax") c);
        assert_eq!((a, b, c), (71, 93, 24));
    }
}
"#).unwrap();
    for backend in ["minclif", "cranelift"] {
        let exe = dir.join(backend);
        let build = Command::new(ZUSTC).arg(&src)
            .args(["--edition=2024", "--no-cache", "-O", &format!("--backend={backend}"), "-o"])
            .arg(&exe).output().unwrap();
        assert!(build.status.success(), "{backend}: {}", String::from_utf8_lossy(&build.stderr));
        assert!(Command::new(exe).status().unwrap().success(), "{backend}");
    }
}
