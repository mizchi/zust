// `[[T; N]]::concat()`: std's `[V]::concat` for `V: Borrow<[T]>` ("`concat` on elements of type `[u8; 2]` is not
// supported" before; image's tiff encoder)
fn main() {
    let words = vec![1u16, 258];
    let bytes: Vec<_> = words.iter().map(|x| x.to_be_bytes()).collect();
    let joined: Vec<u8> = bytes.concat();
    println!("{:?}", joined);
    println!("{:?}", [[1, 2], [3, 4]].concat());
    println!("{:?}", vec![[String::from("a")], [String::from("b")]].concat());
    let none: [[i32; 0]; 3] = [[]; 3];
    println!("{:?}", none.concat());
    println!("{:?}", bytes[1..].concat().iter().map(|&b| b as u32 * 2).sum::<u32>());
    println!("{:?}", [[1.5f32; 3], [2.5; 3]].as_slice().concat().len());
}
