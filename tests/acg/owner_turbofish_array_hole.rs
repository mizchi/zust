// `SV::<[_; 8]>::new()`: the array's element is a hole that only a later `push(x)` fills, through the associated
// type of the impl for arrays (`A::Item`), as parking_lot_core's `SmallVec::<[_; 8]>::new()`.
pub trait Array {
    type Item;
    fn size() -> usize;
}
impl<T, const N: usize> Array for [T; N] {
    type Item = T;
    fn size() -> usize {
        N
    }
}

struct SV<A: Array> {
    v: Vec<A::Item>,
}
impl<A: Array> SV<A> {
    fn new() -> SV<A> {
        SV { v: Vec::new() }
    }
    fn push(&mut self, x: A::Item) {
        self.v.push(x)
    }
    fn len(&self) -> usize {
        self.v.len()
    }
    fn cap(&self) -> usize {
        A::size()
    }
}

// (impls for single lengths, as smallvec without its `const_generics` feature)
pub trait Fixed {
    type Elem;
}
impl<T> Fixed for [T; 2] {
    type Elem = T;
}
impl<T> Fixed for [T; 4] {
    type Elem = (T, T);
}
struct FV<A: Fixed> {
    v: Vec<A::Elem>,
}
impl<A: Fixed> FV<A> {
    fn new() -> FV<A> {
        FV { v: Vec::new() }
    }
    fn push(&mut self, x: A::Elem) {
        self.v.push(x)
    }
}

struct H(u32);

fn main() {
    let mut threads = SV::<[_; 8]>::new();
    threads.push(H(3));
    threads.push(H(4));
    println!("{} {} {}", threads.len(), threads.v[1].0, threads.cap());

    let mut t2 = SV::<[_; 2]>::new();
    for i in 0..3u8 {
        t2.push((i, i as u64));
    }
    println!("{:?}", t2.v);

    let mut t3: SV<[_; 3]> = SV::new();
    t3.push("a");
    println!("{:?} {}", t3.v, t3.cap());

    let mut f2 = FV::<[_; 2]>::new();
    f2.push(1u16);
    let mut f4 = FV::<[_; 4]>::new();
    f4.push((2i64, 3));
    println!("{:?} {:?}", f2.v, f4.v);
}
