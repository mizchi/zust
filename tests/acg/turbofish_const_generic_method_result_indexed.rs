// A method's const generic given by turbofish types its result for what follows the call: indexing it, or a
// slice method on it (`self.record_mut::<6>(at)[2..]`, as lzma-rust2's ppmd allocator does)
struct Mem {
    bytes: Vec<u8>,
}

impl Mem {
    fn record_mut<const N: usize>(&mut self, offset: usize) -> &mut [u8; N] {
        (&mut self.bytes.as_mut_slice()[offset..offset + N]).try_into().unwrap()
    }
    fn rec<const N: usize>(&mut self, offset: usize) -> &mut [u8; N] {
        (&mut self.bytes[offset..offset + N]).try_into().unwrap()
    }
    fn set(&mut self, at: usize, v: u32) {
        self.record_mut::<6>(at)[2..].copy_from_slice(&v.to_le_bytes());
    }
    fn head<T: Copy>(&mut self, _t: T) -> &mut [u8; 4] {
        (&mut self.bytes[..4]).try_into().unwrap()
    }
}

fn main() {
    let mut m = Mem { bytes: vec![0; 12] };
    m.set(3, 0x01020304);
    println!("{:?}", m.bytes);
    m.rec::<6>(0).copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    m.head(1u8)[1..].copy_from_slice(&[7, 7, 7]);
    m.rec::<6>(6)[2..].fill(9);
    println!("{:?}", m.bytes);
    println!("{}", m.rec::<2>(10)[1]);
}
