// A closure parameter's type names an import under another name, which stays the import there (#347's review): only
// the parameter's pattern binds, `|x: (N,)|` binds x, `|(from_ref, n): (u8, N)|` binds from_ref and n; and the binding
// is in the body only, `|N: N|` names the import in its type and in the result type, the parameter in the body
#![allow(non_snake_case, unused_variables)]
use std::collections::HashMap;
use std::num::NonZeroU8 as N;
use std::slice::from_ref;

fn main() {
    let f = |x: (N,)| x.0.get();
    println!("{}", f((N::new(5).unwrap(),)));
    let g = |(from_ref, n): (u8, N)| from_ref + n.get();
    println!("{}", g((1, N::new(2).unwrap())));
    let h = |m: HashMap<u8, N>, k: u8| -> u8 { m[&k].get() };
    let mut m = HashMap::new();
    m.insert(3u8, N::new(7).unwrap());
    println!("{}", h(m, 3));
    let r = |&n: &N| n.get() * 2;
    println!("{}", r(&N::new(4).unwrap()));
    let f4 = |N: N| 42u8;
    println!("{}", f4(std::num::NonZeroU8::new(9).unwrap()));
    let f5 = |N: N| N.get() + 1;
    println!("{}", f5(std::num::NonZeroU8::new(9).unwrap()));
    let f6 = |N: u8| -> N { std::num::NonZeroU8::new(N).unwrap() };
    println!("{}", f6(11));
    let x = 9u8;
    let s: &[u8] = from_ref(&x);
    println!("{:?}", s);
}
