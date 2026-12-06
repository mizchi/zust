use std::num::Wrapping;

fn next(mut x: Wrapping<u32>) -> u32 {
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    (x ^ Wrapping(7u32)).0
}

fn main() {
    println!("{} {}", next(Wrapping(1_406_868_647u32)), (Wrapping(-5i16) ^ Wrapping(12i16)).0);
}
