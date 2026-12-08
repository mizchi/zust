// `u32::from_le_bytes` / `from_be_bytes` / `from_ne_bytes` as fn values, and a conversion through an alias of a
// primitive (`ORDER.map(limb::Limb::from)`, ring)
mod limb {
    pub type Limb = crate::bb::Word;
}
mod bb {
    pub type Word = u64;
}
type Inner = u32;

fn ap<F: Fn([u8; 4]) -> u32>(f: F, x: [u8; 4]) -> u32 {
    f(x)
}

fn main() {
    let a = ap(u32::from_le_bytes, [1, 0, 0, 0]);
    let b = ap(u32::from_be_bytes, [0, 0, 1, 2]);
    let c: Vec<u64> = [[0u8, 0, 0, 0, 0, 0, 0, 2], [3, 0, 0, 0, 0, 0, 0, 0]].iter().copied().map(u64::from_be_bytes).collect();
    let d = u16::from_ne_bytes;
    let e = [[1u8, 128], [255, 255]].map(i16::from_le_bytes);
    let f = [[0u8, 0, 128, 63]].map(f32::from_le_bytes);
    let g = [[63u8, 240, 0, 0, 0, 0, 0, 0]].map(f64::from_be_bytes);
    let h = [[7u8]].map(u8::from_be_bytes);
    println!("{} {} {:?} {} {:?} {:?} {:?} {:?}", a, b, c, d([1, 1]), e, f, g, h);
    let o = [1u64, 2].map(limb::Limb::from);
    let p = [3u16, 4].map(Inner::from);
    let q: Vec<u32> = vec![5u8, 6].into_iter().map(Inner::from).collect();
    println!("{:?} {:?} {:?}", o, p, q);
}
