// `x as *const [_]` / `x as *mut [_]`: a pointer to a slice of the operand's elements (socket2's
// `&*(buf as *const [_] as *const [u8])`).
use std::mem::MaybeUninit;

fn init(buf: &[MaybeUninit<u8>]) -> Vec<u8> {
    unsafe { &*(buf as *const [_] as *const [u8]) }.into()
}

fn main() {
    let b = [MaybeUninit::new(1u8), MaybeUninit::new(2)];
    println!("{:?}", init(&b));
    let x = [1u16, 2];
    let s: &[u16] = &x;
    let p = s as *const [_];
    println!("{}", unsafe { (&*p).len() });
    println!("{}", unsafe { &*p }.len());
    let q = &x as *const [_];
    println!("{:?}", unsafe { &*q }.first());
    let mut y = [3u32, 4, 5];
    let m = &mut y[..] as *mut [_];
    unsafe { (&mut *m)[1] = 9u32 };
    let r = m as *const [_];
    println!("{:?} {}", y, unsafe { &*r }.len());
    let explicit: *const [u16] = s as *const [_];
    println!("{}", unsafe { &*explicit }.len());
}
