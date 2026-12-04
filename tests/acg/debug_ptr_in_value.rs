// `{:?}` of a raw pointer that is a field or an element (a derived Debug's field, an array's or a Vec's element, an
// Option's payload): its address, as `{:?}` of the pointer itself writes it; `{:#?}` zero-extended, as std's.
// The addresses are fixed ones, so the output does not vary.
#[derive(Debug)]
#[allow(dead_code)]
struct S {
    p: *const (),
    q: *mut u8,
}
#[derive(Debug)]
struct W<T>(T);
#[derive(Debug)]
#[allow(dead_code)]
enum E {
    Raw(*const u16),
    Pair { at: *mut i64, n: u8 },
}
fn main() {
    let s = S { p: std::ptr::null(), q: std::ptr::null_mut() };
    println!("{:?}", s);
    println!("{:#?}", s);
    let o = Some(std::ptr::null::<u8>());
    println!("{:?}", o);
    let a = [16usize as *const u32, 255usize as *const u32];
    println!("{:?}", a);
    println!("{:?}", W(4096usize as *mut i64));
    println!("{:?}", (1usize as *const u8, 2u8));
    let v = vec![32usize as *const ()];
    println!("{:?}", v);
    println!("[{:10?}]", W(1usize as *const u8));
    println!("{:?} {:?}", E::Raw(48usize as *const u16), E::Pair { at: 64usize as *mut i64, n: 3 });
    let r = &(8usize as *const u8);
    println!("{:?}", Some(r));
}
