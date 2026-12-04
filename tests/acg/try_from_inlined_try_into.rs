// `usize::try_from(f(..))` where the fn inlined at the argument has a `try_into` of its own (regex-automata, -O)
mod wire {
    pub(crate) fn read_u32(slice: &[u8]) -> u32 {
        let bytes: [u8; 4] = slice[..core::mem::size_of::<u32>()].try_into().unwrap();
        u32::from_ne_bytes(bytes)
    }
}
struct Repr<'a>(&'a [u8]);
impl<'a> Repr<'a> {
    fn has(&self) -> bool { self.0[0] & 2 > 0 }
    fn encoded_pattern_len(&self) -> usize {
        if !self.has() {
            return 0;
        }
        usize::try_from(wire::read_u32(&self.0[9..13])).unwrap()
    }
}
fn main() {
    let v: Vec<u8> = (0..16).map(|i| if i == 0 { 2 } else if i == 9 { 7 } else { 0 }).collect();
    println!("{}", Repr(&v).encoded_pattern_len());
}
