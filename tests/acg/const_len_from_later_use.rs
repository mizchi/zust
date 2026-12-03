// A callee's const parameter used only as an array length, `fn build<const B: usize, V>() -> [M<V>; B]`, solved from
// a later use of the result: a struct literal's field of the caller's own const parameter (aho-corasick's
// `SlimMaskBuilder::from_teddy` into `Slim { teddy, masks }`), a concrete field, and a turbofish's const argument
#[derive(Clone, Copy, Debug)]
struct M<V>(V);

fn build<const B: usize, V: Default + Copy>(seed: u8) -> [M<V>; B] {
    let _ = seed;
    [M(V::default()); B]
}

fn count<const B: usize>(seed: u8) -> [u8; B] {
    [seed; B]
}

struct S<V, const B: usize> {
    masks: [M<V>; B],
    n: u8,
}

impl<V: Default + Copy, const B: usize> S<V, B> {
    fn new(n: u8) -> S<V, B> {
        let masks = build(n);
        S { masks, n }
    }
    fn len(&self) -> usize {
        self.masks.len() + self.n as usize
    }
}

struct Fixed {
    bytes: [u8; 4],
}

struct OppOrder<const N: usize, T> {
    arr: [T; N],
}

fn main() {
    let s: S<u32, 3> = S::new(4);
    println!("{} {:?}", s.len(), s.masks);
    let w: S<u8, 1> = S::new(9);
    println!("{} {:?}", w.len(), w.masks);
    let bytes = count(7);
    let f = Fixed { bytes };
    println!("{:?}", f.bytes);
    let o = OppOrder::<3, u32> { arr: [1, 2, 3] };
    println!("{}", o.arr.iter().sum::<u32>());
}
