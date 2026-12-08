fn main() {
    let bytes = [7u8];
    let pointer = bytes.as_ptr();
    let actual = format!("{pointer:?}");
    println!("{}", actual == format!("0x{:x}", pointer as usize));
}
