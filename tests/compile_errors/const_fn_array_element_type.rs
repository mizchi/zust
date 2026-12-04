const fn byte() -> u8 { 0 }
const VALUE: usize = [255 + 1, byte()][1] as usize;
fn main() {}
