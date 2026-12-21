fn cast<const N: usize>(planes: &[&[u8]]) -> [usize; N] {
    <[_; N]>::try_from(planes).unwrap().map(|a| a.len())
}
fn main() {
    println!("{:?}", cast::<2>(&[&[1], &[2, 3]]));
}
