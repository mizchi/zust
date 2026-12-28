trait Len<T> { const SIZE: usize = 3; }
impl Len<()> for u16 {}
impl Len<i32> for u16 {}

fn main() {
    println!("{}", u16::SIZE);
}
