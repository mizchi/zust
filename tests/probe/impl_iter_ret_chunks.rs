// `-> impl Iterator` of a slice's chunks_exact / chunks / windows (zlib-rs's `SymBuf::iter`): the receiver a slice,
// not a Vec (#262)
struct SymBuf { buf: Vec<u8>, filled: usize }
impl SymBuf {
    fn iter(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.buf.as_slice()[..self.filled].chunks_exact(3).map(|chunk| match *chunk {
            [dist_low, dist_high, lc] => (u16::from_le_bytes([dist_low, dist_high]), lc),
            _ => unreachable!("chunks are exactly 3 elements wide"),
        })
    }
    fn pairs(&self) -> impl Iterator<Item = &[u8]> + '_ { self.buf[..self.filled].chunks(2) }
    fn steps(&self) -> impl Iterator<Item = u8> + '_ { self.buf.as_slice().windows(2).map(|w| w[1].wrapping_sub(w[0])) }
}
fn main() {
    let s = SymBuf { buf: vec![1, 2, 3, 4, 5, 6, 7, 9], filled: 6 };
    println!("{:?}", s.iter().collect::<Vec<_>>());
    println!("{:?}", s.pairs().collect::<Vec<_>>());
    println!("{:?}", s.steps().collect::<Vec<_>>());
}
