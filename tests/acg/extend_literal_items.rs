// `v.extend(arg)` on a Vec whose element is known: the literals in the argument's items are that element's type
// (`I: IntoIterator<Item = T>`), through an iterator, a collection, an array, an Option, a tuple, and by reference
// (std's `Extend<&T>`).
struct B {
    v: Vec<u8>,
}
fn pad<T: Default + Clone>(v: &mut Vec<T>, n: usize) {
    v.extend(core::iter::repeat(T::default()).take(n));
}
fn main() {
    let mut v: Vec<u8> = Vec::new();
    v.extend(core::iter::repeat(0).take(3));
    v.extend(std::iter::repeat(255).take(2));
    v.extend(0..3);
    println!("{:?}", v);
    let mut b = B { v: vec![1] };
    b.v.extend(core::iter::repeat(0).take(2));
    b.v.extend(vec![7, 8]);
    b.v.extend([9, 10]);
    b.v.extend(&[11, 12]);
    b.v.extend(&vec![13]);
    b.v.extend([14, 15].iter());
    b.v.extend(Some(16));
    println!("{:?}", b.v);
    let mut w: Vec<u64> = vec![];
    w.extend(core::iter::once(5));
    w.extend(core::iter::repeat(1).take(2).map(|x| x + 1));
    w.extend((0..3).map(|x| x * 2));
    w.extend(vec![u64::MAX - 1]);
    println!("{:?}", w);
    let mut f: Vec<f32> = vec![];
    f.extend(core::iter::repeat(1.5).take(2));
    f.extend(vec![1.0, 2.5]);
    f.extend(&[0.5]);
    println!("{:?}", f);
    let mut s: Vec<i16> = vec![];
    pad(&mut s, 2);
    s.extend(core::iter::repeat(-1).take(1));
    println!("{:?}", s);
    let mut t: Vec<(u8, u16)> = vec![];
    t.extend((0..2).map(|i| (i, 700)));
    println!("{:?}", t);
    let mut o: Vec<Option<u8>> = vec![];
    o.extend(core::iter::repeat(Some(1)).take(2));
    o.extend([None, Some(2)]);
    println!("{:?}", o);
    let a = [1, 2];
    let mut r: Vec<&u8> = vec![];
    r.extend(a.iter());
    println!("{:?} {}", r, std::mem::size_of_val(&a));
    // (an element that is not known first: the items say it, as before)
    let mut x = Vec::new();
    x.extend(0u16..3);
    println!("{:?} {}", x, std::mem::size_of_val(&x[0]));
    let mut h: std::collections::BinaryHeap<u16> = Default::default();
    h.extend(1..4);
    println!("{:?}", h.into_sorted_vec());
}
