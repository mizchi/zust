fn take(_: &[(u8, u8)]) {}
fn main() {
    let n = 1;
    take(&[(n, n.wrapping_add(1)); 2]);
}
