trait Convert<T> { fn convert(self) -> T; }
impl Convert<u16> for [u8; 2] {
    fn convert(self) -> u16 { u16::from_ne_bytes(self) }
}
fn read(r: &[u8; 2]) -> u16 { r.convert() }
fn main() { println!("{}", read(&[3u8, 0])); }
