// A boxed slice written with spaces, converted by `From::from` and `Vec::from`
fn convert(b: Box< [u8]>) -> Vec<u8> {
    From::from(b)
}
fn convert2(b: Box< [u16] >) -> Vec<u16> {
    Vec::from(b)
}
fn main() {
    let x: Box< [u8]> = vec![3u8, 4].into();
    println!("{:?} {:?}", convert(x), convert2(vec![7u16].into()));
}
