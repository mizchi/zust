fn main() {
    let mut bytes = [0u8; 7];
    let words = [1u32, 2, 3, 4];
    let mut chunks = bytes.chunks_exact_mut(2);
    let mut source = words.iter();
    let mut zipped = chunks.by_ref().zip(source.by_ref());
    println!("{}", zipped.len());
    if let Some((chunk, value)) = zipped.next() {
        chunk[0] = *value as u8;
    }
    println!("{}", zipped.len());
    zipped.for_each(|(chunk, value)| chunk[0] = *value as u8);
    println!("{} {}", chunks.into_remainder().len(), *source.next().unwrap());
    println!("{} {} {}", bytes[0], bytes[2], bytes[4]);
}
