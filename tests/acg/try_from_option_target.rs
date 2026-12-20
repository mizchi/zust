fn bytes(n: u64) -> Option<usize> {
    TryFrom::try_from(1 + n.div_ceil(8)).ok()
}
fn main() {
    println!("{:?}", bytes(24));
}
