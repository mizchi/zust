use std::marker::PhantomData;
struct Span<A, B, C>(PhantomData<(A, B, C)>);
impl<A, B, C> Span<A, B, C> {
    fn encodable(len: usize) -> bool { len < 100 }
}
fn check<T, O>(len: usize) {
    assert!(
        Span::<u8, T, O>::encodable(len),
        "capacity exceeded: {} > {}",
        len,
        100,
    );
    debug_assert!(Span::<u8, T, O>::encodable(len), "dbg {}", len);
}
fn main() {
    check::<u16, u32>(5);
    assert!(Span::<u8, u16, u32>::encodable(7), "x {}", 1);
    assert_eq!(Span::<u8, u8, u8>::encodable(7), true, "eq {}", 1);
    assert_ne!(Span::<u8, u8, u8>::encodable(700), true, "ne {} {}", 2, Span::<u8, u8, u8>::encodable(1));
    println!("ok");
}
