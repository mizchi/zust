// (#464 review) an exhausted RangeInclusive as an index: empty at its end + 1, as std's into_slice_range
fn main() {
    let v = [10, 20, 30];
    let mut r = 1usize..=1;
    println!("{:?}", r.next());
    println!("{:?} {:?}", v.get(r.clone()), &v[r.clone()]);
    let mut q = 2usize..=2;
    q.next();
    println!("{:?} {:?}", v.get(q.clone()), "abc".get(q.clone()));
    let mut w = 0usize..=2;
    w.next();
    println!("{:?} {:?}", v.get(w.clone()), &v[w]);
    more();
}
// (and a range bound to a name for a str's get, splitn with a call for its count)
fn count() -> usize { 2 }
fn more() {
    let s = "abc";
    let r = 0..2;
    println!("{:?}", s.get(r));
    let v: Vec<&str> = "a,b,c".splitn(count(), |c: char| c == ',').collect();
    println!("{:?}", v);
    // (a clone of a reference to a range: the range behind it)
    let b = [1u8, 2, 3];
    let rr = &(0usize..2);
    println!("{:?} {:?}", b.get(rr.clone()), &b[rr.clone()]);
}
