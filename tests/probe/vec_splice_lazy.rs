// `Vec::splice` puts the replacement in when the returned iterator is dropped, as std's: the replacement iterator is not
// run before, and the removed elements not taken are dropped first (#432's review)
use std::cell::Cell;
struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn main() {
    let c = Cell::new(0);
    let mut v = vec![1, 2, 3];
    let s = v.splice(0..1, std::iter::from_fn(|| { c.set(c.get() + 1); Some(9) }).take(1));
    println!("{}", c.get());
    drop(s);
    println!("{} {:?}", c.get(), v);
    let mut d = vec![D(1), D(2), D(3), D(4)];
    let mut s = d.splice(1..3, vec![D(7), D(8)]);
    println!("took {:?}", s.next().map(|x| x.0));
    drop(s);
    println!("{:?}", d.iter().map(|x| x.0).collect::<Vec<_>>());
    // (not dropped here: zustc drops a Vec's elements in another order than std's, a matter of its own)
    std::mem::forget(d);
    let mut w = vec![1u32, 2, 3];
    for x in w.splice(0..2, std::iter::repeat(5u32).take(3)) {
        println!("out {}", x);
    }
    let mut u = vec![1u32, 2];
    let n = u.splice(2..2, vec![3u32]).count();
    println!("{:?} {} {:?}", w, n, u);
}
