// std's fmt traits of std types that pass them on: Wrapping / Saturating / NonZero in a radix (and NonZero as an
// exponent), references in a radix or as an exponent, a fn pointer's and an AtomicPtr's address, Pin's Pointer,
// and fn pointers no written type names (`[foo, bar]`, an `if` of two fns) formatted with `{:?}`
use std::fmt::{LowerExp, LowerHex, Pointer};
use std::num::{NonZeroU8, Saturating, Wrapping};
use std::sync::atomic::AtomicPtr;

fn foo() {}
fn bar() {}

fn hex<T: LowerHex>(t: T) -> String {
    format!("{:x}", t)
}

fn exp<T: LowerExp>(t: T) -> String {
    format!("{:e}", t)
}

fn addr<T: Pointer>(t: T) -> String {
    format!("{:p}", t)
}

fn main() {
    let w = Wrapping(255u8);
    println!("{:x} {:X} {:o} {:b} {:08b}", w, w, w, w, Wrapping(5u8));
    let s = Saturating(-1i8);
    println!("{:x} {:X} {:o} {:b}", s, s, s, s);
    let n = NonZeroU8::new(200).unwrap();
    println!("{:x} {:#x} {:X} {:o} {:b} {:e} {:E}", n, n, n, n, n, n, n);
    let b = 171u8;
    let r = &b;
    let mut m = 10u8;
    let m2 = 10u8;
    println!("{:x} {:x} {:b} {:o}", r, &r, &mut m, &&m2);
    let f = 1500.0f64;
    println!("{:e} {:E}", &f, &&f);
    println!("{} {} {}", hex(&b), hex(w), hex(n));
    println!("{} {} {}", exp(&f), exp(n), exp(&n));

    let p: fn() = foo;
    println!("{}", format!("{:p}", p) == format!("{:#x}", p as usize));
    println!("{}", addr(p) == format!("{:p}", p));
    let mut x = 7u8;
    let raw: *mut u8 = &mut x;
    let a = AtomicPtr::new(raw);
    println!("{} {}", format!("{:?}", a) == format!("{:?}", raw), format!("{:p}", a) == format!("{:p}", raw));
    let pinned = Box::pin(5u8);
    let inner: *const u8 = &*pinned;
    println!("{} {}", format!("{:p}", pinned) == format!("{:p}", inner), addr(&pinned) != String::new());

    let fs = [foo, bar];
    let shown = format!("{:?}", fs);
    println!("{} {}", shown.starts_with("[0x"), shown.matches("0x").count());
    let pick = |c: bool| if c { foo } else { bar };
    let g = pick(true);
    println!("{} {}", format!("{:?}", g).starts_with("0x"), format!("{:?}", g) == format!("{:?}", fs[0]));
    let v = vec![foo, bar];
    println!("{}", format!("{:?}", v) == shown);
}
