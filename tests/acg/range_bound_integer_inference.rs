use core::cmp::min;

trait Buffer {
    fn remaining(&self) -> usize;

    fn get_byte(&mut self) -> u8 {
        self.remaining() as u8
    }
}

impl Buffer for &[u8] {
    fn remaining(&self) -> usize {
        self.len()
    }
}

fn count(buf: &mut impl Buffer) -> u64 {
    let mut bits = 0;
    for index in 0..min(10, buf.remaining()) {
        let byte = buf.get_byte();
        bits |= u64::from(byte & 0x7f) << (index * 7);
    }
    bits
}

fn main() {
    println!("{}", count(&mut &[1u8, 2, 3][..]));
}
