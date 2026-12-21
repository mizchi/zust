fn test<const CN: usize>() {
    let mut t = vec![0f32; 6];
    let chunks = t.as_chunks_mut::<CN>().0.iter_mut();
    for (idx, dst) in (1..9u8).zip(chunks) {
        let px = dst.map(|v| v + idx as f32);
        dst[0] = px[0];
    }
    println!("{:?}", t);
}
fn main() {
    test::<1>();
    test::<2>();
}
