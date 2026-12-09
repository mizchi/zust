// `usize::from(buffer[0])` where the program names NonZero: every `from` of usize is then one of the prelude's From
// impls, and the one indexed first is `impl From<NonZero<usize>> for usize`. An argument whose type the inference does
// not know yet (the output of a program's Index, of a Vec's) stays its own type, a widening cast's, as rustc takes it.
// Before, block-buffer's `let pos = usize::from(buffer[0]);` failed with "expected `NonZero<usize>`, found `u8`"
use std::num::NonZero;
use std::ops::Index;
struct Arr<T>([T; 4]);
impl<T> Index<usize> for Arr<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T { &self.0[i] }
}
fn get(a: &Arr<u8>) -> usize { usize::from(a[0]) }
fn get16(a: &Arr<u16>) -> u32 { u32::from(a[1]) }
fn main() {
    let n = NonZero::new(3usize).unwrap();
    let a = Arr([5u8, 0, 0, 0]);
    let b = Arr([1u16, 9, 0, 0]);
    println!("{} {} {}", get(&a), get16(&b), usize::from(n));
    let v = vec![7u8];
    println!("{}", usize::from(v[0]));
    let w: Vec<u16> = vec![40, 2];
    println!("{}", u64::from(w[0]) + u64::from(w[1]));
}
