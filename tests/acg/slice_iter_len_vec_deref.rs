// The slice iterators' ExactSizeIterator (num-bigint's `chunks(2).map(f)` as an `ExactSizeIterator` argument), and a
// Vec's slice as a match place (`match **xs { [] => .., [x] => .. }` with xs: `&mut Vec<u64>`, num-bigint's BigDigits),
// and a Deref-to-slice struct passed where its slice goes (a deref coercion), whose `clone` / `to_owned` stay its own
use std::ops::Deref;

fn exact<I: ExactSizeIterator<Item = u64>>(i: I) -> usize {
    i.len()
}

fn first(c: &[u32]) -> u64 {
    c[0] as u64
}

enum Digits {
    Inline(Option<u64>),
    Heap(Vec<u64>),
}

impl Digits {
    fn shrink(&mut self) {
        if let Digits::Heap(xs) = self {
            match **xs {
                [] => *self = Digits::Inline(None),
                [x] => *self = Digits::Inline(Some(x)),
                _ => xs.shrink_to(xs.len() + 1),
            }
        }
    }
    fn is_normal(&self) -> bool {
        match self {
            Digits::Inline(Some(0)) => false,
            Digits::Inline(_) => true,
            Digits::Heap(xs) => !matches!(**xs, [.., 0]),
        }
    }
}

impl Deref for Digits {
    type Target = [u64];
    fn deref(&self) -> &[u64] {
        match self {
            Digits::Inline(None) => &[],
            Digits::Inline(Some(x)) => std::slice::from_ref(x),
            Digits::Heap(v) => v,
        }
    }
}

impl Clone for Digits {
    fn clone(&self) -> Self {
        match self {
            Digits::Inline(x) => Digits::Inline(*x),
            Digits::Heap(v) => Digits::Heap(v.clone()),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        match &mut *self {
            Digits::Heap(xs) if xs.capacity() != 0 => {
                xs.clear();
                xs.extend_from_slice(source);
            }
            _ => *self = source.clone(),
        }
    }
}

fn total(s: &[u64]) -> u64 {
    s.iter().sum()
}

impl Digits {
    fn owned_copy(&self, source: &Digits) -> Digits {
        let t = total(source);
        let mut d = source.to_owned();
        if t > 100 {
            d = Digits::Inline(None);
        }
        d
    }
}

// (not Clone: its `to_owned` is the slice's, a Vec)
struct Bytes(Vec<u8>);
impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

fn main() {
    let mut v = vec![1u32, 2, 3, 4, 5];
    println!("{}", exact(v.chunks(2).map(first as fn(&[u32]) -> u64)));
    println!("{}", exact(v.chunks(2).map(|c| c[0] as u64)));
    let mut c = v.chunks(2);
    c.next();
    println!("{} {} {}", c.len(), v.windows(2).len(), v.windows(9).len());
    let mut e = v.chunks_exact(2);
    e.next();
    println!("{} {}", e.len(), ExactSizeIterator::len(&v.chunks_exact(2)));
    println!("{} {}", v.chunks_mut(2).len(), v.chunks_mut(5).len());
    let mut w = v.windows(3);
    w.next();
    w.next();
    println!("{}", w.len());

    let mut d = Digits::Heap(vec![7]);
    println!("{}", d.is_normal());
    d.shrink();
    if let Digits::Inline(Some(x)) = d {
        println!("{x}");
    }
    let mut z = Digits::Heap(vec![1, 0]);
    println!("{}", z.is_normal());
    z.shrink();
    let mut u = vec![1u64, 0];
    let r = &mut u;
    match **r {
        [ref mut a, _] => *a += 5,
        _ => {}
    }
    println!("{:?} {}", u, matches!(*u, [.., 0]));

    let mut a = Digits::Inline(Some(3));
    a.clone_from(&Digits::Heap(vec![1, 2]));
    let mut b = Digits::Heap(Vec::with_capacity(4));
    b.clone_from(&Digits::Inline(Some(9)));
    let c = a.owned_copy(&b);
    println!("{:?} {:?} {:?} {}", &*a, &*b, &*c, total(&c));
    let v: Vec<u8> = Bytes(vec![4, 5]).to_owned();
    println!("{:?}", v);
}
