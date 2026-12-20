macro_rules! apply {
    ($item:item $other:item) => { #[cfg(unix)] $item #[cfg(not(unix))] $other };
}
apply! { macro_rules! size { () => {u64}; } macro_rules! size { () => {u32}; } }
const A: size!() = 1;
macro_rules! choose {
    (if #[cfg($cond:meta)] { $yes:item } else { $no:item }) => {
        #[cfg($cond)] $yes
        #[cfg(not($cond))] $no
    };
}
choose! {
    if #[cfg(all())] {
        macro_rules! word { () => { u32 }; }
    } else {
        macro_rules! word { () => { u16 }; }
    }
}
const B: word!() = 70000;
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
    assert_eq!(B, 70000u32);
    assert_eq!((first(17), second(42)), (17, 42));
}
