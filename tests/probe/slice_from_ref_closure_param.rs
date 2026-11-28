// A closure's parameter named as an imported `slice::from_ref` (or a std item imported under another name) is the
// parameter in the closure's body: `|from_ref: &u8| *from_ref` (#347's review); a call after the closure, in the same
// argument list, is still slice's
use std::mem::drop as release;
use std::slice::from_ref;

fn apply(f: impl Fn(&u8) -> u8, s: &[u8]) -> u8 {
    f(&s[0])
}

fn main() {
    let x = 4u8;
    let v = vec![1u8, 2, 3];
    let f = |from_ref: &u8| -> u8 { *from_ref };
    println!("{}", f(&7));
    let a: Vec<u8> = v.iter().map(|from_ref| *from_ref + 1).collect();
    println!("{:?}", a);
    println!("{}", apply(|from_ref| *from_ref * 2, from_ref(&x)));
    let g = move |(from_ref, b): (u8, u8)| from_ref + b;
    println!("{}", g((1, 2)));
    let h = |release: u8| -> u8 { release + 1 };
    println!("{}", h(5));
    release(v);
    let s: &[u8] = from_ref(&x);
    println!("{:?}", s);
}
