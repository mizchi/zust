macro_rules! apply {
    ($item:item $other:item) => { #[cfg(unix)] $item #[cfg(not(unix))] $other };
}
apply! { macro_rules! size { () => {u64}; } macro_rules! size { () => {u32}; } }
const A: size!() = 1;
macro_rules! items {
    ($($item:item)*) => { $($item)* };
}
items! {
    fn first(data: usize) -> usize {
        macro_rules! read { () => { data }; }
        read!()
    }
    fn second(other: usize) -> usize {
        macro_rules! read { () => { other }; }
        read!()
    }
}
fn main() {
    println!("{}", A);
    assert_eq!((first(17), second(42)), (17, 42));
}
