use std::mem;

fn small() -> impl Sized { 1u16 }
fn large() -> impl Sized { 1u64 }
fn ordinary() -> u32 { 1 }

const fn width<T>(_make: fn() -> T) -> usize { mem::size_of::<T>() }
const fn alignment<T>(_: fn() -> T) -> usize { ::core::mem::align_of::<T>() }

struct Small([u8; width(small)]);
struct Large([u8; width(large)]);
struct Aligned([u8; alignment(large)]);
struct Explicit([u8; width::<u32>(ordinary)]);

fn main() {
    println!("{} {} {} {}", mem::size_of::<Small>(), mem::size_of::<Large>(),
        mem::size_of::<Aligned>(), mem::size_of::<Explicit>());
}
