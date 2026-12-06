fn count<I: IntoIterator<IntoIter = impl ExactSizeIterator<Item = u8>>>(v: I) -> usize {
    v.into_iter().len()
}
fn main() { println!("{}", count([1_u8, 2])); }
