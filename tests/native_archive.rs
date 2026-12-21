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
