// `r as *const _` whose pointee nothing else names: the operand's, as rustc's cast check settles it last
// (parking_lot_core's `ts.as_ref().map(|ts_ref| ts_ref as *const _).unwrap_or(ptr::null())`, passed to a
// variadic `syscall`).
use std::ptr;

struct Ts {
    sec: i64,
    nsec: i64,
}

fn size_at<T>(p: *const T) -> (usize, bool) {
    (std::mem::size_of::<T>(), p.is_null())
}

unsafe fn read<T: Copy>(p: *const T) -> T {
    unsafe { *p }
}

fn main() {
    let ts = Some(Ts { sec: 3, nsec: 4 });
    let ts_ptr = ts.as_ref().map(|ts_ref| ts_ref as *const _).unwrap_or(ptr::null());
    println!("{:?}", size_at(ts_ptr));
    let back: *const Ts = ts_ptr;
    println!("{}", unsafe { (*back).sec + (*back).nsec });

    let none: Option<Ts> = None;
    let np = none.as_ref().map(|r| r as *const _).unwrap_or(ptr::null());
    println!("{:?}", size_at(np));

    let mut x = 5u8;
    let q = Some(&mut x).map(|r| r as *mut _).unwrap();
    println!("{:?}", size_at(q));
    println!("{x}");

    let y = 7u32;
    let p = &y as *const _;
    println!("{}", unsafe { read(p) });

    // (a hole that a use names is that use's: a pointer to an array's first element)
    let a = [1u16, 2, 3];
    let first: *const u16 = &a as *const _;
    println!("{}", unsafe { *first.add(2) });
    let whole = &a as *const _;
    println!("{:?}", size_at(whole));

    // (through a pointer)
    let pp = p as *const _;
    println!("{}", unsafe { read(pp) });
}
