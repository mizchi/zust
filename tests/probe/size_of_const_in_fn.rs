// size_of / align_of of a struct, an enum, an option of a pointer and an array in a fn's const contexts: an array
// length (semver's `[0u8; mem::size_of::<Identifier>()]`), a local's array type, a const block, a const item in a
// const fn (twox-hash's `const _: () = assert!(mem::align_of::<u8>() <= mem::align_of::<Lane>());`)
use std::mem::{self, align_of, size_of};
use std::ptr::NonNull;

#[repr(C)]
struct Header {
    tag: u8,
    len: u32,
}

#[derive(Clone, Copy)]
enum Kind {
    A,
    B(u16),
}

type Lane = u64;

struct Lanes([Lane; 4]);

impl Lanes {
    const fn bytes(&self) -> usize {
        const _: () = assert!(mem::align_of::<u8>() <= mem::align_of::<Lane>());
        self.0.len() * size_of::<Lane>()
    }
}

fn main() {
    let buf = [0u8; size_of::<Header>()];
    println!("{}", buf.len());
    let n = const { size_of::<Header>() + align_of::<Header>() };
    println!("{}", n);
    let k: [u8; size_of::<Kind>()] = [1; size_of::<Kind>()];
    println!("{} {}", k.len(), k[1]);
    // (the size code generation gives it: 16 bytes in zustc, which has no niche for it, 8 in rustc)
    let o = [0u8; size_of::<Option<NonNull<Header>>>()];
    println!("{}", o.len() == size_of::<Option<NonNull<Header>>>());
    let a = [0u8; size_of::<[u32; 3]>() * 2 + align_of::<[u32; 3]>()];
    println!("{}", a.len());
    let l = Lanes([0; 4]);
    println!("{}", l.bytes());
    for k in [Kind::A, Kind::B(7)] {
        if let Kind::B(x) = k {
            println!("{x}");
        }
    }
    let h = Header { tag: 1, len: 2 };
    println!("{} {}", h.tag, h.len);
}
