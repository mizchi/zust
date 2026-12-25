use std::cell::Cell;
use std::pin::Pin;
struct State { metadata: Pin<Box<[Cell<u32>; 7]>> }
impl State {
    fn serialize(&self) -> Vec<u8> {
        let meta = &self.metadata;
        let bytes = meta.iter().flat_map(|cell| cell.get().to_le_bytes().into_iter());
        println!("{}", meta.len());
        bytes.collect()
    }
}
fn main() {
    let s = State { metadata: Box::pin(Default::default()) };
    s.metadata[1].set(0x04030201);
    println!("{:?}", s.serialize());
    println!("{} {}", borrowed(&[]), borrowed(&[3, 4]));
}
fn borrowed(nums: &[u8]) -> usize {
    let pin = Pin::new(nums);
    let outer = &&pin;
    if outer.is_empty() { 0 } else { outer.len() + *outer.iter().next().unwrap() as usize }
}
