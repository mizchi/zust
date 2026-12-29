// `(&v).into_iter()` and `IntoIterator::into_iter(&v)` of a std collection whose elements are number literals, typed by
// what the items are collected into: they iterate by reference.

use std::collections::*;
fn main() {
    let v = vec![1, 2, 3];
    let r = &v;
    let t: Vec<&i64> = r.into_iter().collect();
    let mut w = vec![1, 2];
    for x in (&mut w).into_iter() {
        *x += 1u8;
    }
    let u: Vec<&u8> = IntoIterator::into_iter(&w).collect();
    let mut d = VecDeque::from([1, 2]);
    let e: Vec<&mut u16> = (&mut d).into_iter().collect();
    for x in e {
        *x += 1;
    }
    println!("{:?} {:?} {:?} {:?}", v, t, u, d);
    let s: BTreeSet<_> = [3, 4].into_iter().collect();
    let q: Vec<&u32> = (&s).into_iter().collect();
    println!("{q:?}");
    let mut m = BTreeMap::new();
    m.insert(1, 2);
    let q: Vec<(&u32, &u8)> = (&m).into_iter().collect();
    println!("{q:?}");
    let o = Some(4);
    let q: Vec<&u32> = (&o).into_iter().collect();
    println!("{q:?}");
    let a = [4];
    let q: Vec<&u32> = (&a).into_iter().collect();
    println!("{q:?}");
}
