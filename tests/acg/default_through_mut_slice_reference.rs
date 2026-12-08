trait ByteBuffer {
    fn remaining(&self) -> usize;
    fn has_remaining(&self) -> bool {
        self.remaining() != 0
    }
}

impl ByteBuffer for &[u8] {
    fn remaining(&self) -> usize {
        self.len()
    }
}

impl<T: ByteBuffer + ?Sized> ByteBuffer for &mut T {
    fn remaining(&self) -> usize {
        (**self).remaining()
    }
    fn has_remaining(&self) -> bool {
        (**self).has_remaining()
    }
}

fn try_merge(buffer: impl ByteBuffer) -> bool {
    buffer.has_remaining()
}

fn try_decode(mut buffer: impl ByteBuffer) -> bool {
    try_merge(&mut buffer)
}

fn main() {
    let slice: &[u8] = &[8, 42];
    let empty: &[u8] = &[];
    println!("{} {}", try_decode(slice), try_decode(empty));
}
