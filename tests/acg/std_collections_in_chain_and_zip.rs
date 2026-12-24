// std's collections beside Vec, VecDeque and Option given to zip / chain: `&C`, `&mut C` and `C` iterate as their
// iter, iter_mut and into_iter do
use std::collections::*;
fn main() {
    let hs: HashSet<u8> = [3u8].into_iter().collect();
    let bs: BTreeSet<u8> = [4u8, 5].into_iter().collect();
    let mut hm: HashMap<u8, u8> = [(1u8, 2u8)].into_iter().collect();
    let mut bm: BTreeMap<u8, u8> = [(3u8, 4u8)].into_iter().collect();
    let bh: BinaryHeap<u8> = [6u8, 7].into_iter().collect();
    let mut ll: LinkedList<u8> = [8u8].into_iter().collect();
    let mut a = [1u8, 2];
    let n = a.iter().chain(&hs).count()
        + a.iter().chain(&bs).map(|x| *x as usize).sum::<usize>()
        + a.iter().zip(&bs).count()
        + a.into_iter().chain(hs.clone()).count()
        + a.into_iter().chain(bs.clone()).sum::<u8>() as usize
        + hm.iter().chain(&bm).count()
        + bm.iter().chain(&bm).map(|(k, v)| (k + v) as usize).sum::<usize>()
        + a.iter().chain(&bh).count()
        + a.iter().chain(&ll).map(|x| *x as usize).sum::<usize>()
        + a.into_iter().chain(ll.clone()).count();
    let g = hm.clone();
    for (k, v) in hm.iter_mut().chain(&mut bm) {
        *v += *k;
    }
    for (x, y) in a.iter_mut().zip(&mut ll) {
        *x += *y;
        *y += 1;
    }
    let mut s: Vec<u8> = a.iter().chain(&bh).copied().collect();
    s.sort();
    println!("{n} {:?} {:?} {:?} {:?} {}", s, bm, ll, hm.get(&1), g.len());
}
