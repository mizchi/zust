// The slice iterators' ExactSizeIterator (num-bigint's `chunks(2).map(f)` as an `ExactSizeIterator` argument), and a
// Vec's slice as a match place (`match **xs { [] => .., [x] => .. }` with xs: `&mut Vec<u64>`, num-bigint's BigDigits)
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
}
