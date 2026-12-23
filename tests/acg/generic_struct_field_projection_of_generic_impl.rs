// A generic struct's field of a projection whose impl gives the associated type by a generic struct,
// `<StandardAlloc as Allocator<u8>>::AllocatedMemory` beside `impl<T> Allocator<T> for StandardAlloc { type
// AllocatedMemory = WrapBox<T>; }`: laid out once that impl's associated type is read (brotli-decompressor's
// `Decompressor<R: Read>`)
use std::io::Read;

pub trait SliceWrapper<T> {
    fn slice(&self) -> &[T];
}

pub trait Allocator<T> {
    type AllocatedMemory: SliceWrapper<T> + Default;
    fn alloc_cell(&mut self, len: usize) -> Self::AllocatedMemory;
}

#[derive(Default, Debug)]
pub struct WrapBox<T>(Box<[T]>);

impl<T> SliceWrapper<T> for WrapBox<T> {
    fn slice(&self) -> &[T] {
        &self.0
    }
}

#[derive(Default, Clone, Copy)]
pub struct StandardAlloc {}

impl<T: Clone + Default> Allocator<T> for StandardAlloc {
    type AllocatedMemory = WrapBox<T>;
    fn alloc_cell(&mut self, len: usize) -> WrapBox<T> {
        WrapBox(vec![T::default(); len].into_boxed_slice())
    }
}

pub struct Custom<R: Read, B: SliceWrapper<u8>, A: Allocator<u8>, C: Allocator<u32>> {
    input: R,
    buf: B,
    alloc: A,
    table: C::AllocatedMemory,
}

pub struct Decompressor<R: Read>(Custom<R, <StandardAlloc as Allocator<u8>>::AllocatedMemory, StandardAlloc, StandardAlloc>);

pub enum Source<R: Read> {
    Plain(R),
    Packed(Box<Decompressor<R>>, <StandardAlloc as Allocator<u16>>::AllocatedMemory),
}

impl<R: Read> Decompressor<R> {
    pub fn new(input: R, n: usize) -> Self {
        let mut alloc = StandardAlloc::default();
        let buf = alloc.alloc_cell(n);
        let table = <StandardAlloc as Allocator<u32>>::alloc_cell(&mut alloc, 2);
        Decompressor(Custom { input, buf, alloc, table })
    }

    pub fn fill(&mut self) -> usize {
        let mut tmp = [0u8; 8];
        let n = self.0.input.read(&mut tmp).unwrap();
        let mut b = self.0.alloc.alloc_cell(n);
        b.0.copy_from_slice(&tmp[..n]);
        self.0.buf = b;
        n
    }
}

fn main() {
    let mut d = Decompressor::new(std::io::Cursor::new(vec![7u8, 8, 9]), 5);
    println!("{} {}", d.0.buf.slice().len(), d.0.table.slice().len());
    println!("{} {:?}", d.fill(), d.0.buf.slice());
    let s = Source::Packed(Box::new(d), WrapBox(vec![1u16, 2].into_boxed_slice()));
    match s {
        Source::Plain(_) => println!("plain"),
        Source::Packed(d, w) => println!("{:?} {:?}", d.0.buf, w.slice()),
    }
    let p: Source<&[u8]> = Source::Plain(&[1, 2]);
    if let Source::Plain(r) = p {
        println!("{}", r.len());
    }
}
