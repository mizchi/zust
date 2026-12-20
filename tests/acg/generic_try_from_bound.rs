fn conv<U: TryFrom<u32>>(s: u32) -> Option<U> {
    U::try_from(s).ok()
}
fn main() {
    let a: Option<u8> = conv(300);
    let b: Option<u8> = conv(7);
    println!("{:?} {:?}", a, b);
}
