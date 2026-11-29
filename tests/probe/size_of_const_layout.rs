// size_of / align_of of a type that is not a primitive, in a constant: by the layout code generation gives it.
// semver's `const PTR_BYTES: usize = mem::size_of::<NonNull<u8>>();`, read by a field's array length while the struct
// is laid out, and twox-hash's `mem::size_of::<Bytes>()` of `type Bytes = [u8; 32];`
use std::mem;
use std::ptr::NonNull;

const PTR_BYTES: usize = mem::size_of::<NonNull<u8>>();
const TAIL_BYTES: usize = 8 * (PTR_BYTES < 8) as usize - PTR_BYTES * (PTR_BYTES < 8) as usize;

#[repr(C, align(8))]
struct Identifier {
    head: NonNull<u8>,
    tail: [u8; TAIL_BYTES],
}

#[repr(C)]
struct Pair {
    a: u8,
    b: u32,
    c: u16,
}

enum E {
    A(u32),
    B,
}

type Bytes = [u8; 32];

const BYTES_IN_LANE: usize = mem::size_of::<Bytes>();
const PAIR: usize = mem::size_of::<Pair>();
const PAIR_ALIGN: usize = mem::align_of::<Pair>();
const E_SIZE: usize = mem::size_of::<E>();
const E_ALIGN: usize = mem::align_of::<E>();
// (zustc lays out `Option<NonNull<T>>` without a niche, 16 bytes to rustc's 8: the constant is the size code generation
// gives it, as `size_of` at run time)
const OPT: usize = mem::size_of::<Option<NonNull<u32>>>();
const OPT_ALIGN: usize = mem::align_of::<Option<NonNull<u32>>>();
const ARR: usize = mem::size_of::<[u32; 3]>();
const ARR_ALIGN: usize = mem::align_of::<[u32; 3]>();
const IDENT: usize = mem::size_of::<Identifier>();
const IDENT_ALIGN: usize = mem::align_of::<Identifier>();
// (an instance of a generic struct of the program, and a tuple)
struct Wrap<T>(T, u8);
const WRAP: usize = mem::size_of::<Wrap<u32>>() + mem::size_of::<(u8, u16)>();

// (a field's array length that reads another struct's size, through a constant)
struct Twice {
    data: [u8; PAIR * 2],
}

// (and of a struct declared after it, which it does not hold)
struct Ahead {
    data: [u8; mem::size_of::<Later>() + mem::align_of::<Later>()],
}

struct Later {
    a: u64,
    b: u32,
}

// (twox-hash's const argument: `data.split_first_chunk::<BYTES_IN_LANE>()`)
fn chunks(mut data: &[u8]) -> (usize, usize) {
    let mut n = 0;
    while let Some((chunk, rest)) = data.split_first_chunk::<BYTES_IN_LANE>() {
        n += chunk[0] as usize;
        data = rest;
    }
    (n, data.len())
}

fn main() {
    println!("{} {} {}", PTR_BYTES, TAIL_BYTES, BYTES_IN_LANE);
    println!("{} {} {} {} {} {}", PAIR, PAIR_ALIGN, E_SIZE, E_ALIGN, ARR, ARR_ALIGN);
    println!("{} {} {}", OPT == mem::size_of::<Option<NonNull<u32>>>(), OPT >= PTR_BYTES, OPT_ALIGN);
    println!("{} {} {}", IDENT, IDENT_ALIGN, WRAP);
    let id = Identifier { head: NonNull::dangling(), tail: [0; TAIL_BYTES] };
    println!("{} {}", id.tail.len(), id.head == NonNull::dangling());
    let t = Twice { data: [1; PAIR * 2] };
    println!("{} {}", t.data.len(), mem::size_of::<Twice>());
    let (a, l) = (Ahead { data: [0; 24] }, Later { a: 1, b: 2 });
    println!("{} {}", a.data.len(), l.a + l.b as u64);
    let (n, rest) = chunks(&[1; 70]);
    println!("{} {}", n, rest);
    let p = Pair { a: 1, b: 2, c: 3 };
    println!("{}", p.a as u32 + p.b + p.c as u32);
    let w = Wrap(5u32, 6);
    println!("{}", w.0 + w.1 as u32);
    for e in [E::A(4), E::B] {
        match e {
            E::A(x) => println!("{x}"),
            E::B => println!("b"),
        }
    }
}
