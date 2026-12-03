// `B: Into<Box<[u8]>>` (regex-syntax's `Hir::literal`) given a Vec, a borrowed slice and a `Box<[u8]>` itself
struct Hir(Box<[u8]>);
impl Hir {
    fn literal<B: Into<Box<[u8]>>>(lit: B) -> Hir {
        let bytes = lit.into();
        Hir(bytes)
    }
}
fn main() {
    let a = Hir::literal(vec![1u8, 2, 3]);
    let b = Hir::literal(&b"ab"[..]);
    let c = Hir::literal("xyz".as_bytes());
    let d: Box<[u8]> = vec![7u8, 8].into_boxed_slice();
    let e = Hir::literal(d);
    println!("{} {} {} {:?}", a.0.len(), b.0.len(), c.0.len(), e.0);
}
