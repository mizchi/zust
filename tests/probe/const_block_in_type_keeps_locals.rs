// A const expression inside a type position, a `{ .. }` block in a turbofish or an array's length after its `;`, is an
// expression with its own locals (#347's review): `f::<{ let n = 3; n }>()` beside `use std::mem::size_of as n;` reads
// the block's `n`, and a closure's or fn's parameter stays the parameter there; the type around it names the import
#![allow(unused_imports, non_snake_case, unused_variables)]
use std::mem::size_of as n;
use std::num::NonZeroU8 as N;

fn f<const X: usize>() -> usize {
    X
}

fn g(n: usize) -> usize {
    let v: [u8; { let n = 2; n }] = [0; 2];
    f::<{ let n = 1; n }>() + v.len() + n
}

fn main() {
    println!("{}", f::<{ let n = 3; n }>());
    let a: [u8; { let n = 2; n }] = [1, 2];
    println!("{}", a.len() + n::<u32>());
    println!("{}", g(10));
    let h = |N: u8| f::<{ let N = 4usize; N }>() + N as usize;
    println!("{}", h(1));
    let k = |N: u8| {
        let w: [N; { let N = 1; N }] = [std::num::NonZeroU8::new(N).unwrap()];
        w[0].get()
    };
    println!("{}", k(6));
}
