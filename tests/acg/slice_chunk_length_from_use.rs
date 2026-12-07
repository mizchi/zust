use std::ops::{Deref, DerefMut};

struct Wrapped<const N: usize>([u8; N]);

impl<const N: usize> Deref for Wrapped<N> {
    type Target = [u8; N];
    fn deref(&self) -> &[u8; N] { &self.0 }
}

impl<const N: usize> DerefMut for Wrapped<N> {
    fn deref_mut(&mut self) -> &mut [u8; N] { &mut self.0 }
}

fn write_wrapped(buffer: &mut Wrapped<9>) {
    let (prefix, _) = buffer.split_at_mut(9);
    let (chunks, tail) = prefix.as_chunks_mut();
    for (chunk, value) in chunks.iter_mut().zip([3u32, 4].iter()) {
        *chunk = value.to_be_bytes();
    }
    tail[0] = 127;
}

fn pairs(values: &[[u8; 2]]) { println!("{:?}", values); }

fn main() {
    let bytes = [1, 2, 3, 4, 5];
    let (chunks, tail) = bytes.as_chunks();
    pairs(chunks);
    println!("{:?}", tail);

    let mut buffer = [0u8; 9];
    let (chunks, tail) = buffer.as_chunks_mut();
    for (chunk, value) in chunks.iter_mut().zip([1u32, 2].iter()) {
        *chunk = value.to_be_bytes();
    }
    tail[0] = 255;
    println!("{:?}", buffer);

    let mut wrapped = Wrapped([0; 9]);
    write_wrapped(&mut wrapped);
    let (chunks, _) = wrapped.as_chunks();
    pairs(chunks);
    println!("{:?}", wrapped.0);

    let (head, chunks) = bytes.as_rchunks();
    pairs(chunks);
    println!("{:?}", head);

    let (head, chunks) = wrapped.as_rchunks_mut();
    for (chunk, value) in chunks.iter_mut().zip([5u32, 6].iter()) {
        *chunk = value.to_be_bytes();
    }
    head[0] = 63;
    println!("{:?}", wrapped.0);
}
