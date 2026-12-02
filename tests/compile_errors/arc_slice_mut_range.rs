use std::sync::Arc;
fn main() {
    let mut a: Arc<[u8]> = Arc::from(vec![1u8, 2]);
    let s = &mut a[..];
    s[0] = 9;
}
