// Several `const _` in one fn body, as a macro's size assertions write them (zerocopy's, ahash's): each an item
macro_rules! assert_sz {
    ($t:ty, $n:expr) => { const _: () = assert!(core::mem::size_of::<$t>() == $n); };
}
fn f() -> u32 {
    assert_sz!(u32, 4);
    assert_sz!(u64, 8);
    const _: () = ();
    7
}
fn g() -> u32 {
    const _: u8 = 1;
    const _: u16 = 2;
    3
}
fn main() {
    println!("{} {}", f(), g());
}
