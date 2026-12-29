trait Len<T> { const SIZE: usize; }
struct S;
impl Len<()> for S { const SIZE: usize = 1; }
impl Len<i32> for S { const SIZE: usize = 2; }

fn main() {
    println!("{}", S::SIZE);
}
