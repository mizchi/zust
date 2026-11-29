// `size_hint`: Iterator's default (0, None) for a program's iterator, and std's bounds for vec::IntoIter (proc-macro2's
// rcvec.rs forwards to it), the slice iterators, Chars / Bytes and the adapters
struct W {
    v: Vec<u8>,
}
impl Iterator for W {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        self.v.pop()
    }
}
struct Exact {
    inner: std::vec::IntoIter<u8>,
}
impl Iterator for Exact {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        self.inner.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}
fn main() {
    let w = W { v: vec![1, 2] };
    println!("{:?}", w.size_hint());
    let mut it = vec![1, 2, 3].into_iter();
    it.next();
    println!("{:?}", it.size_hint());
    let e = Exact { inner: vec![4u8, 5, 6, 7].into_iter() };
    println!("{:?}", e.size_hint());
    let v = [1, 2, 3, 4, 5];
    println!("{:?}", v.iter().map(|x| x + 1).size_hint());
    println!("{:?}", v.iter().filter(|x| **x > 2).size_hint());
    println!("{:?}", v.iter().enumerate().skip(2).size_hint());
    println!("{:?}", v.iter().take(3).size_hint());
    println!("{:?}", v.iter().take(9).size_hint());
    println!("{:?}", v.iter().zip(v.iter().skip(1)).size_hint());
    println!("{:?}", v.iter().chain(v.iter()).size_hint());
    println!("{:?}", v.iter().rev().cloned().size_hint());
    println!("{:?}", v.iter().copied().take_while(|x| *x < 3).size_hint());
    println!("{:?}", v.iter().skip_while(|x| **x < 3).size_hint());
    let mut p = v.iter().peekable();
    p.peek();
    println!("{:?}", p.size_hint());
    println!("{:?}", v.iter().fuse().inspect(|_| {}).size_hint());
    println!("{:?}", "héllo".chars().size_hint());
    println!("{:?}", "héllo".bytes().size_hint());
    let mut m = vec![1, 2];
    println!("{:?}", m.iter_mut().size_hint());
    println!("{:?}", W { v: vec![1] }.map(|x| x).filter_map(|x| Some(x)).size_hint());
}
