// `Vec::from` of a boxed slice that the program only makes with `into_boxed_slice` (no type written)
fn main() {
    let b = vec![1u8, 2, 3].into_boxed_slice();
    let v = Vec::from(b);
    println!("{:?} {}", v, v.len());
}
