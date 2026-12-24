static DOUBLE: &(dyn Fn(i32) -> i32 + Sync) = &|x| x * 2;
const TRIPLE: &dyn Fn(i32) -> i32 = &|x| x * 3;
fn factory() -> &'static dyn Fn(i32) -> i32 {
    TRIPLE
}
fn main() {
    println!("{} {} {}", DOUBLE(2), TRIPLE(2), factory()(3));
}
