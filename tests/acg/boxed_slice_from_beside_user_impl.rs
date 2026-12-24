// der 0.8.3 (feature alloc) src/referenced.rs:74: `Box::from(*self)` with `*self: &[u8]`,
// in a crate that also has `impl From<BytesOwned> for Box<[u8]>` (src/bytes.rs:254).
struct BytesOwned {
    inner: Box<[u8]>,
}

impl From<BytesOwned> for Box<[u8]> {
    fn from(bytes: BytesOwned) -> Box<[u8]> {
        bytes.inner
    }
}

fn main() {
    let s: &[u8] = &[1, 2, 3];
    let b: Box<[u8]> = Box::from(s);
    let back: Box<[u8]> = Box::from(BytesOwned { inner: b });
    println!("{:?}", back);
    let a = <Box<[u8]>>::from(s);
    let b = Box::<[u8]>::from(s);
    let c = <Box<[u8]> as From<&[u8]>>::from(s);
    let d: Box<[u8]> = Box::from(vec![1u8, 2]);
    println!("{:?} {:?} {:?} {:?}", a, b, c, d);
}
