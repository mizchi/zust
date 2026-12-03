// An array's `map` with a closure whose result type comes only from the expected array (aho-corasick's
// `array.map(|builder| builder.build())` for `[Mask<V>; BYTES]`): the closure's return type is the expected element
#[derive(Clone, Copy, Debug, Default)]
struct Mask<V> { lo: V }
fn mk<V: Default>() -> V { V::default() }
fn masks(bs: [u8; 2]) -> [Mask<u32>; 2] {
    bs.map(|_| Mask { lo: mk() })
}
fn main() {
    let bs = [1u8, 2];
    let r: [u32; 2] = bs.map(|_| mk());
    let q: [Mask<u16>; 2] = bs.map(|_| Mask::default());
    let s = bs.map(|_| mk());
    let t: [u64; 2] = s;
    println!("{:?} {:?} {:?} {:?}", r, q, t, masks(bs));
}
