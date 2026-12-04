trait Y {
    type U: ?Sized;
}
impl Y for i32 {
    type U = str;
}
trait X<T: Y>
where
    <T as Y>::U: Clone,
{
    fn f() {}
}
impl X<i32> for u8 {}
fn main() {
    <u8 as X<i32>>::f();
}
