// `size_of::<T>()` / `align_of::<T>()` of a type that is no primitive, where a constant is needed (#373): a free const
// of a prelude type (semver's `size_of::<NonNull<u8>>()`) through another const into a field's array length, an
// associated const's `size_of::<Self>()` (hashbrown's `Group::WIDTH`) in a signature's array length, a struct's size
// in a field's and in an expression's array length, an enum's and an array's
use std::mem::{align_of, size_of};
use std::ptr::NonNull;

const PTR_BYTES: usize = size_of::<NonNull<u8>>();
const TAIL_BYTES: usize = 8 * (PTR_BYTES < 8) as usize - PTR_BYTES * (PTR_BYTES < 8) as usize;

#[repr(C, align(8))]
struct Identifier {
    head: NonNull<u8>,
    tail: [u8; TAIL_BYTES],
}

#[derive(Clone, Copy)]
struct Group([u8; 16]);
impl Group {
    const WIDTH: usize = size_of::<Self>();
    fn empty() -> [u8; Group::WIDTH] {
        [0xff; Group::WIDTH]
    }
}

struct Pair {
    a: u32,
    b: u16,
}
struct Buf {
    x: [u8; size_of::<Pair>()],
    y: [u16; align_of::<Pair>()],
}

enum Shape {
    Dot,
    Line(u32, u32),
}
const SHAPE: usize = size_of::<Shape>();
const PAIRS: usize = size_of::<[Pair; 3]>();

fn main() {
    let id = Identifier { head: NonNull::dangling(), tail: [0; TAIL_BYTES] };
    println!("{} {} {}", PTR_BYTES, id.tail.len(), size_of::<Identifier>());
    println!("{} {}", Group::WIDTH, Group::empty().len());
    let b = Buf { x: [1; size_of::<Pair>()], y: [2; align_of::<Pair>()] };
    println!("{} {} {}", b.x.len(), b.y.len(), size_of::<Buf>());
    let a = [0u8; size_of::<Pair>() * 2];
    println!("{} {} {}", a.len(), SHAPE, PAIRS);
    let p = Pair { a: 1, b: 2 };
    if let Shape::Line(x, y) = (Shape::Line(p.a, p.b as u32)) {
        println!("{}", x + y);
    }
    let _ = Shape::Dot;
}
