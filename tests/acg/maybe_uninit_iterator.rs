// A payload's function pointer cannot provide a niche through MaybeUninit.
// In particular, every uninitialized item of a collection must be counted.
use std::mem::{size_of, MaybeUninit};

struct Job {
    _ptr: *const (),
    _call: unsafe fn(*const ()),
}

fn allocate<T>(len: usize) -> Box<[MaybeUninit<T>]> {
    (0..len).map(|_| MaybeUninit::<T>::uninit()).collect()
}

fn main() {
    println!("{}", allocate::<Job>(64).len());
    println!("{}", size_of::<Option<MaybeUninit<fn()>>>());
    println!("{}", size_of::<Option<MaybeUninit<&u8>>>());
    println!("{}", size_of::<Option<MaybeUninit<bool>>>());
    println!("{}", size_of::<Option<Job>>());
}
