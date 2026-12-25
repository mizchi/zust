use std::cell::Cell;
struct Memory {
    meta: Vec<Cell<u32>>,
    msg: Vec<u8>,
}
impl Memory {
    fn bytes(&self) -> impl Iterator<Item = u8> + '_ {
        let meta = &self.meta;
        let msg = &self.msg;
        let meta_iter = meta.iter().flat_map(|i| i.get().to_le_bytes().into_iter());
        let iter = msg.iter().copied();
        meta_iter.chain(iter)
    }
}
fn main() {
    let m = Memory {
        meta: vec![Cell::new(7)],
        msg: vec![9],
    };
    for n in m.bytes() {
        println!("{}", n);
    }
}
