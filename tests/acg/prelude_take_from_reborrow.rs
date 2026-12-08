// A prelude method whose result is of its type parameters (`Option::take`'s `Option<T>`, `Vec::pop`'s) holds what
// the receiver points to, not the receiver's borrow (issue 1391)
fn main() {
    let mut t = (Some(1u8), Some("b"));
    let r = &mut t;
    let (_, b) = &mut *r;
    let x = b.take().expect("x");
    let (a, _) = &mut *r;
    let y = a.take();
    println!("{} {:?}", x, y);
    let mut v = vec![1];
    let p = v.pop();
    v.push(2);
    let mut o = Some(String::from("a"));
    let q = &mut o;
    let z = q.take();
    o = None;
    println!("{:?} {:?} {:?} {:?}", p, v, z, o);
}
