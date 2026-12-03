// An impl's const parameter in an associated const's type, named like a const of the program: the parameter (#682's review)
const N: usize = 2;
struct S<const M: usize>;
impl<const N: usize> S<N> {
    const A: [u8; N] = [0; N];
}
fn main() {
    let a = S::<4>::A;
    println!("{} {}", a.len(), N);
}
