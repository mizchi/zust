// An associated type of an impl that leaves the trait's argument open, `impl<T> Allocator<T> for StandardAlloc
// { type AllocatedMemory = WrapBox<T>; }` (brotli-decompressor's alloc-stdlib), reached through the trait's
// arguments: written qualified in a struct field declared before the impl, and as a bounded parameter's
// `A::AllocatedMemory` in a generic fn's and an impl method's bodies.
pub trait Slice<T> {
    fn slice(&self) -> &[T];
}

// (the generic struct, with a field that projects an impl declared below)
pub struct Decompressor<R>(Custom<R, <StandardAlloc as Allocator<u8>>::AllocatedMemory, StandardAlloc>);
#[derive(Debug)]
struct Pair<R>(R, <StandardAlloc as Tagged<u16>>::Tag);

pub trait Allocator<T> {
    type AllocatedMemory: Slice<T> + Default;
    fn alloc_cell(&mut self, len: usize) -> Self::AllocatedMemory;
}
trait Tagged<T> {
    type Tag;
}

#[derive(Default, Debug)]
pub struct WrapBox<T>(Box<[T]>);
impl<T> Slice<T> for WrapBox<T> {
    fn slice(&self) -> &[T] {
        &self.0
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct StandardAlloc {}
impl<T: Clone + Default> Allocator<T> for StandardAlloc {
    type AllocatedMemory = WrapBox<T>;
    fn alloc_cell(&mut self, len: usize) -> WrapBox<T> {
        WrapBox(vec![T::default(); len].into_boxed_slice())
    }
}
#[derive(Debug)]
struct Mark<T>(T);
impl<T> Tagged<T> for StandardAlloc {
    type Tag = Mark<T>;
}

pub struct Custom<R, B: Slice<u8>, A: Allocator<u8>>(R, B, A);
impl<R> Decompressor<R> {
    pub fn new(r: R, n: usize) -> Self {
        let mut alloc = StandardAlloc::default();
        let buffer = <StandardAlloc as Allocator<u8>>::alloc_cell(&mut alloc, n);
        Decompressor(Custom(r, buffer, alloc))
    }
    pub fn len(&self) -> usize {
        (self.0).1.slice().len()
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct HuffmanCode {
    pub bits: u8,
}
pub struct State<A8: Allocator<u8>, AHC: Allocator<HuffmanCode>> {
    pub a8: A8,
    pub ahc: AHC,
    pub codes: AHC::AllocatedMemory,
    pub bytes: A8::AllocatedMemory,
}

fn decode<A8: Allocator<u8>, AHC: Allocator<HuffmanCode>>(s: &mut State<A8, AHC>) -> usize {
    let codes: AHC::AllocatedMemory = std::mem::replace(&mut s.codes, AHC::AllocatedMemory::default());
    let n = codes.slice().len();
    s.codes = s.ahc.alloc_cell(n + 2);
    let bytes: &A8::AllocatedMemory = &s.bytes;
    n + bytes.slice().len()
}

impl<A8: Allocator<u8>, AHC: Allocator<HuffmanCode>> State<A8, AHC> {
    fn grow(&mut self, by: usize) -> usize {
        let old: A8::AllocatedMemory = std::mem::take(&mut self.bytes);
        let fresh: A8::AllocatedMemory = self.a8.alloc_cell(old.slice().len() + by);
        self.bytes = fresh;
        let codes: Option<&AHC::AllocatedMemory> = Some(&self.codes);
        self.bytes.slice().len() * 10 + codes.map_or(0, |c| c.slice().len())
    }
}

fn main() {
    let d = Decompressor::new(5u8, 7);
    println!("{} {}", d.len(), d.0 .0);
    let pair = Pair(1u8, Mark(4u16));
    println!("{:?} {}", pair, pair.1 .0 + 1);
    let empty = <StandardAlloc as Allocator<u8>>::AllocatedMemory::default();
    println!("{}", empty.slice().len());

    let mut a8 = StandardAlloc::default();
    let mut ahc = StandardAlloc::default();
    let codes = <StandardAlloc as Allocator<HuffmanCode>>::alloc_cell(&mut ahc, 3);
    let bytes = <StandardAlloc as Allocator<u8>>::alloc_cell(&mut a8, 4);
    let mut s = State { a8, ahc, codes, bytes };
    println!("{}", decode(&mut s));
    println!("{} {}", s.codes.slice().len(), s.codes.slice()[0].bits);
    println!("{}", s.grow(2));
}
