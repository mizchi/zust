// A slice's windows, chunks, chunks_exact and chunks_mut from the back, as std's DoubleEndedIterator impls give them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limb(u64);

fn main() {
    let v = [1u8, 2, 3, 4, 5];
    let w: Vec<&[u8]> = v.windows(2).rev().collect();
    let c: Vec<&[u8]> = v.chunks(2).rev().collect();
    let e: Vec<&[u8]> = v.chunks_exact(2).rev().collect();
    println!("{:?}\n{:?}\n{:?}", w, c, e);

    // (from both ends: the chunks left between, and the remainder kept where it was)
    let mut it = v.chunks(2);
    println!("{:?} {:?} {} {:?}", it.next_back(), it.next(), it.len(), it.collect::<Vec<_>>());
    let mut ex = v.chunks_exact(2);
    println!("{:?} {} {:?}", ex.next_back(), ex.len(), ex.remainder());
    println!("{:?} {:?} {:?}", ex.next_back(), ex.next_back(), ex.next());
    let mut ws = v.windows(3);
    println!("{:?} {:?} {:?} {}", ws.next_back(), ws.next(), ws.next_back(), ws.len());
    println!("{:?} {:?}", v.chunks(2).nth_back(1), v.windows(4).rev().last());

    // (of a struct's slice, and mutably)
    let mut limbs = vec![Limb(1), Limb(2), Limb(3)];
    for (i, ch) in limbs.chunks_mut(2).rev().enumerate() {
        ch[0].0 += 10 * (i as u64 + 1);
    }
    let backs: Vec<u64> = limbs.chunks(2).rev().map(|c| c.iter().map(|l| l.0).sum()).collect();
    println!("{:?} {:?}", limbs, backs);
    let empty: [u8; 0] = [];
    println!("{:?} {:?} {:?}", empty.chunks(3).next_back(), empty.windows(1).next_back(), [7u8].chunks_exact(2).next_back());
}
