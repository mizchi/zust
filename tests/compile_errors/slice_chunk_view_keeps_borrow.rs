fn main() {
    let mut values = vec![1u8, 2, 3];
    let (chunks, tail) = values.as_chunks_mut::<2>();
    values.push(4);
    println!("{} {}", chunks[0][0], tail[0]);
}
