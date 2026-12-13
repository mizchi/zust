trait Visit<T> {
    fn visit<R>(self, f: impl FnOnce(&mut T) -> R) -> R
    where
        Self: Sized,
    {
        self.run(f)
    }
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R;
}

impl<T> Visit<T> for &mut [T] {
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self[0])
    }
}

impl<T> Visit<T> for (&mut [T], &[T]) {
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0[0])
    }
}

fn use_it(data: &mut [u64]) -> u64 {
    data.visit(|x| *x += 1);
    Visit::visit(data, |x| {
        *x += 1;
        *x
    })
}

mod imported {
    pub trait Scan {
        fn scan(self) -> u8 where Self: Sized { 3 }
    }
    impl<T> Scan for &mut [T] {}
}

mod hidden {
    pub trait Scan {
        fn scan(self) -> u8 where Self: Sized { 7 }
    }
    impl<T> Scan for &mut [T] {}
}

use imported::Scan;

trait Pull<T> {
    fn first(&mut self) -> T { self.pull() }
    fn pull(&mut self) -> T;
}

impl<T: Copy> Pull<T> for &[T] {
    fn pull(&mut self) -> T {
        let item = self[0];
        *self = &self[1..];
        item
    }
}

fn take_two(data: &mut &[u8]) -> (u8, u8) {
    let first = data.first();
    (first, data.first())
}

mod shared {
    trait Peek {
        fn first(&self) -> usize { 9 }
    }

    impl Peek for &[u8] {}

    pub fn read(data: &&[u8]) -> usize {
        data.first()
    }
}

trait Chunk {
    fn chunk(&self) -> &[u8];

    fn read_word(&mut self) -> Option<u16> {
        const SIZE: usize = core::mem::size_of::<u16>();
        self.chunk().get(..SIZE).map(|bytes| unsafe {
            u16::from_be_bytes(*(bytes as *const _ as *const [_; SIZE]))
        })
    }
}

impl Chunk for &[u8] {
    fn chunk(&self) -> &[u8] { self }
}

fn prefix<T: Chunk>(source: T) -> Option<u8> {
    source.chunk().get(..2).map(|bytes| bytes[0])
}

fn main() {
    assert_eq!(use_it(&mut [4]), 6);
    let data: &mut [u8] = &mut [0];
    assert_eq!(data.scan(), 3);
    let mut data: &[u8] = b"ab";
    assert_eq!(take_two(&mut data), (b'a', b'b'));
    assert!(data.is_empty());
    assert_eq!(shared::read(&data), 9);
    let mut bytes: &[u8] = b"ab";
    assert_eq!((&mut bytes).read_word(), Some(0x6162));
    assert_eq!(prefix(bytes), Some(b'a'));
    let mut short: &[u8] = b"a";
    assert_eq!((&mut short).read_word(), None);
}
