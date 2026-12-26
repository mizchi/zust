// Two impls of a generic trait for reference types that overlap in Self (rustix's `Buffer<T>` for `&mut [T]` and
// for `&mut [MaybeUninit<T>]`, which xattr fills): a call in a body generic over `B: Buffer<u8>` is of the impl
// whose trait argument is u8, and so is the bound's `B::Output`.
use std::mem::MaybeUninit;

pub trait Buffer<T>: Sized {
    type Output;
    fn len(&self) -> usize;
    unsafe fn assume_init(self, len: usize) -> Self::Output;
}

impl<T> Buffer<T> for &mut [T] {
    type Output = usize;
    fn len(&self) -> usize {
        <[T]>::len(self)
    }
    unsafe fn assume_init(self, len: usize) -> usize {
        len
    }
}

impl<'a, T> Buffer<T> for &'a mut [MaybeUninit<T>] {
    type Output = (&'a mut [T], &'a mut [MaybeUninit<T>]);
    fn len(&self) -> usize {
        <[MaybeUninit<T>]>::len(self) + 100
    }
    unsafe fn assume_init(self, len: usize) -> Self::Output {
        let (init, uninit) = self.split_at_mut(len);
        (unsafe { &mut *(init as *mut [MaybeUninit<T>] as *mut [T]) }, uninit)
    }
}

fn fill<B: Buffer<u8>>(buf: B) -> std::io::Result<B::Output> {
    let n = buf.len() % 100;
    Ok(unsafe { buf.assume_init(n.min(3)) })
}

fn size<B: Buffer<u8>>(buf: &B) -> usize {
    buf.len()
}

fn allocate_loop<F>(mut get_value: F) -> std::io::Result<Vec<u8>>
where
    F: for<'a> FnMut(&'a mut [MaybeUninit<u8>]) -> std::io::Result<&'a mut [u8]>,
{
    let mut arr = [MaybeUninit::<u8>::new(7); 8];
    let v = get_value(&mut arr)?;
    Ok(v.to_vec())
}

fn main() {
    let r = allocate_loop(|buf| Ok(fill(buf)?.0)).unwrap();
    println!("{:?}", r);
    let mut bytes = [1u8, 2];
    let mut uninit = [MaybeUninit::<u8>::new(3); 5];
    println!("{} {}", size(&&mut bytes[..]), size(&&mut uninit[..]));
    let (init, rest) = fill(&mut uninit[..]).unwrap();
    println!("{:?} {} {}", init, <[MaybeUninit<u8>]>::len(rest), fill(&mut bytes[..]).unwrap());
}
