fn main() {
    let mut a = [0u8; 4];
    for chunk in a.chunks_exact_mut(2) {
        *TryInto::<&mut [u8; 2]>::try_into(chunk).unwrap() = [2, 3];
    }
    println!("{:?}", a);
}
