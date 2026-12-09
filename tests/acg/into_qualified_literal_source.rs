// `<u8 as Into<usize>>::into(7)`: the qualified source types the literal
fn main() { let a = <u8 as Into<usize>>::into(7); println!("{}", a); }
