trait A {
    fn scaled(&self) -> u32 {
        12
    }
}
trait B {
    fn scaled(&self) -> u32 {
        34
    }
}
impl A for u16 {}
impl B for u16 {}
fn a<T: A>(xs: &[T]) -> u32 {
    xs.iter().map(|x| x.scaled()).sum()
}
fn b<T: B>(xs: &[T]) -> u32 {
    xs.iter().take(1).map(|x| x.scaled()).sum()
}
fn main() {
    println!("{} {}", a(&[1u16]), b(&[1u16]));
}
