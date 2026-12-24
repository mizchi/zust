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
