// `TryInto::<[u8; 4]>::try_into(c)` of a slice: std's copying `TryFrom<&[T]> for [T; N]`, also as a closure's result
// (image-webp's `.map(|c| TryInto::<[u8; 4]>::try_into(c).unwrap())`)
fn main() {
    let table_data: Vec<u8> = (0..16).collect();
    let mut table: Vec<[u8; 4]> = table_data
        .chunks_exact(4)
        .map(|c| TryInto::<[u8; 4]>::try_into(c).unwrap())
        .collect();
    table.resize(8, [0; 4]);
    let fixed: &[[u8; 4]; 8] = table.as_slice().try_into().unwrap();
    println!("{:?} {}", fixed[1], fixed.len());
    let c: &[u8] = &table_data[4..8];
    let a = TryInto::<[u8; 4]>::try_into(c).unwrap();
    let short = std::convert::TryInto::<[u8; 4]>::try_into(&table_data[..3]);
    println!("{:?} {}", a, short.is_err());
}
