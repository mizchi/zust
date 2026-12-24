#![allow(non_camel_case_types)]

trait Tag {
    type Code;
}

impl Tag for [u8; 0] {
    type Code = u8;
}

impl Tag for [u8; 4294967296] {
    type Code = u16;
}

impl Tag for [u8; usize::MAX] {
    type Code = u32;
}

fn width<u16>() -> usize {
    std::mem::size_of::<u16>()
}

fn main() {
    let a: <[u8; 0] as Tag>::Code = 1u8;
    let b: <[u8; 4294967296] as Tag>::Code = 2u16;
    let c: <[u8; usize::MAX] as Tag>::Code = 3u32;
    println!("{} {} {} {}", a, b, c, width::<u64>());
}
