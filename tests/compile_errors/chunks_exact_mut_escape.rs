fn bad() -> std::slice::ChunksExactMut<'static, u8> {
    let mut data = vec![1u8, 2, 3];
    data.chunks_exact_mut(2)
}

fn main() {
    let _ = bad();
}
