// `let i: Buffer<Luma<_>, _> = Buffer::from_raw(w, bytes).unwrap();` with `C: Deref<Target = [P::Subpixel]>`: the
// bytes' type gives the `_` of `Luma<_>` ("cannot infer type parameter `P`" at the use of `i` before; image's jpeg
// encoder)
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

trait Primitive: Copy + std::fmt::Debug {}
impl Primitive for u8 {}
impl Primitive for u16 {}
impl Primitive for i64 {}

trait Pixel {
    type Subpixel: Primitive;
    const CHANNELS: u8;
}

struct Luma<T>([T; 1]);
struct Rgb<T>([T; 3]);

impl<T: Primitive> Pixel for Luma<T> {
    type Subpixel = T;
    const CHANNELS: u8 = 1;
}

impl<T: Primitive> Pixel for Rgb<T> {
    type Subpixel = T;
    const CHANNELS: u8 = 3;
}

trait WithColor {
    const COLOR: u8;
}
impl WithColor for Luma<u8> {
    const COLOR: u8 = 8;
}
impl WithColor for Luma<u16> {
    const COLOR: u8 = 16;
}
impl WithColor for Rgb<u8> {
    const COLOR: u8 = 24;
}
impl WithColor for Rgb<u16> {
    const COLOR: u8 = 48;
}

struct Buffer<P: Pixel, C> {
    data: C,
    width: u32,
    _p: PhantomData<P>,
}

impl<P, C> Buffer<P, C>
where
    P: Pixel,
    C: Deref<Target = [P::Subpixel]>,
{
    fn from_raw(width: u32, data: C) -> Option<Buffer<P, C>> {
        if data.len() < width as usize {
            None
        } else {
            Some(Buffer {
                data,
                width,
                _p: PhantomData,
            })
        }
    }

    fn first(&self) -> P::Subpixel {
        self.data[0]
    }
}

impl<P: Pixel, C: DerefMut<Target = [P::Subpixel]>> Buffer<P, C> {
    fn of_mut(data: C) -> Self {
        Buffer {
            width: data.len() as u32,
            data,
            _p: PhantomData,
        }
    }

    fn set(&mut self, x: P::Subpixel) {
        self.data[0] = x;
    }
}

trait View {
    type Pixel: Pixel;
    fn size(&self) -> usize;
}

impl<P: Pixel, C: Deref<Target = [P::Subpixel]>> View for Buffer<P, C> {
    type Pixel = P;
    fn size(&self) -> usize {
        self.data.len() + self.width as usize
    }
}

fn encode<I: View>(image: &I) -> (u8, u8, usize)
where
    I::Pixel: WithColor,
{
    (<I::Pixel as Pixel>::CHANNELS, I::Pixel::COLOR, image.size())
}

fn copied<T: Copy, C: Deref<Target = T>>(c: C) -> T {
    *c
}

fn bytes<S, C: Deref<Target = [S]>>(c: C) -> usize {
    c.len() * std::mem::size_of::<S>()
}

fn main() {
    let bytes_of: &[u8] = &[1, 2, 3];
    let i: Buffer<Luma<_>, _> = Buffer::from_raw(3, bytes_of).unwrap();
    println!("{:?} {:?}", encode(&i), i.first());
    let i: Buffer<Rgb<_>, Vec<_>> = Buffer::from_raw(1, vec![1u16, 2, 3]).unwrap();
    println!("{:?} {:?}", encode(&i), i.first());
    let mut a = [7u16, 8];
    let mut i: Buffer<Luma<_>, _> = Buffer::of_mut(&mut a[..]);
    i.set(300);
    println!("{:?} {:?}", encode(&i), i.first());
    let mut i: Buffer<Luma<_>, Box<[_]>> = Buffer::of_mut(vec![5i64, 6].into_boxed_slice());
    i.set(-3);
    println!("{:?} {}", i.first(), std::mem::size_of_val(&i.first()));
    println!("{} {}", copied(&3u8), copied(Box::new('x')));
    println!("{} {}", bytes(vec![1u32, 2]), bytes(&[1u16, 2][..]));
}
