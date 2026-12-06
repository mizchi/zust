use std::marker::PhantomData;
struct LL<T> { n: usize, _p: PhantomData<T> }
impl<T> LL<T> { fn new() -> Self { LL { n: 0, _p: PhantomData } } }
fn main() {
    let v: Vec<LL<u8>> = std::iter::repeat_with(|| LL::new()).take(3).collect();
    println!("{}", v.len() + v[0].n);
    let b: Box<[LL<u16>]> = std::iter::repeat_with(|| LL::new()).take(2).collect();
    println!("{}", b.len());
    let it = std::iter::repeat_with(|| LL::new());
    let c: Vec<LL<u32>> = it.take(1).collect();
    println!("{}", c.len());
}
