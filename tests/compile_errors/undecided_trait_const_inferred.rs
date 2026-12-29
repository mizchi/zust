trait Len<T> { const SIZE: usize = 3; }
struct S;
impl Len<()> for S {}
impl Len<i32> for S { const SIZE: usize = 2; }

fn main() {
    println!("{}", <S as Len<_>>::SIZE);
}
