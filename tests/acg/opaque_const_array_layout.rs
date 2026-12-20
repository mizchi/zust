fn windows<const N: usize>(x: [u8; N]) -> impl Iterator<Item = u8> {
    (0..2).flat_map(move |_| x)
}
fn main() {
    println!("{:?}", windows([1, 2]).collect::<Vec<_>>());
}
