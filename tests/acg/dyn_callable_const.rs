#![allow(coherence_leak_check)]

trait Descriptor {
    const KIND: u32;
}

impl<A, R> Descriptor for dyn Fn(A) -> R {
    const KIND: u32 = 1;
}
impl<A, R> Descriptor for dyn Fn(&A) -> R {
    const KIND: u32 = 2;
}
// Reverse the declaration order for FnMut.
impl<A, R> Descriptor for dyn FnMut(&mut A) -> R {
    const KIND: u32 = 3;
}
impl<A, R> Descriptor for dyn FnMut(A) -> R {
    const KIND: u32 = 4;
}

fn kind<T: Descriptor + ?Sized>() -> u32 {
    T::KIND
}

fn main() {
    println!("{}", kind::<dyn Fn(i32) -> usize>());
    println!("{}", kind::<dyn Fn(&i32) -> usize>());
    println!("{}", kind::<dyn Fn(&'static i32) -> usize>());
    println!("{}", kind::<dyn FnMut(&mut i32)>());
    println!("{}", kind::<dyn FnMut(&'static mut i32)>());
}
