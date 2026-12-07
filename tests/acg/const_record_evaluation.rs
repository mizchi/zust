struct Source { bytes: [u8; 1] }
impl Source {
    const fn bytes(&self) -> [u8; 1] { self.bytes }
    const fn assign(mut self) -> [u8; 1] {
        self.bytes[0] = !0 >> 4;
        if self.bytes[0] == 15 { self.bytes } else { [0] }
    }
}
struct Container([u8; 2]);
impl Container {
    const fn new<const N: usize>(bytes: &[u8; N]) -> Self { Self([bytes[0], bytes[1]]) }
}
static BY_VALUE: u8 = (Source { bytes: [42] }).bytes()[0];
static ASSIGNED: [u8; 1] = (Source { bytes: [0] }).assign();
static LET_BOUND: u8 = { let value = Container::new(b"ab"); value.0[1] };
static ENDIAN_TYPE: bool = u16::from_le_bytes([0, 0]) == (1 / ((!0 >> 7) + 1));
fn main() { println!("{} {} {} {}", BY_VALUE, ASSIGNED[0], LET_BOUND, ENDIAN_TYPE); }
