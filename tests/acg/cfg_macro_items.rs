macro_rules! apply {
    ($item:item $other:item) => { #[cfg(unix)] $item #[cfg(not(unix))] $other };
}
apply! { macro_rules! size { () => {u64}; } macro_rules! size { () => {u32}; } }
const A: size!() = 1;
fn main() {
    println!("{}", A);
}
