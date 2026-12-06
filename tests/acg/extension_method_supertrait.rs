#![allow(dead_code)]

mod first {
    pub trait BaseOne { fn number(&self) -> u32; }
    pub struct Fuse<T>(pub T);
    pub trait ExtensionOne: BaseOne {
        fn fuse(self) -> Fuse<Self> where Self: Sized { Fuse(self) }
    }
    impl<T: BaseOne> ExtensionOne for T {}
}
mod second {
    pub trait BaseTwo { fn number(&self) -> u32; }
    pub struct Fuse<T>(pub T);
    pub trait ExtensionTwo: BaseTwo {
        fn fuse(self) -> Fuse<Self> where Self: Sized { Fuse(self) }
    }
    impl<T: BaseTwo> ExtensionTwo for T {}
}
struct Number(u32);
impl second::BaseTwo for Number { fn number(&self) -> u32 { self.0 } }
struct FirstNumber(u32);
impl first::BaseOne for FirstNumber { fn number(&self) -> u32 { self.0 } }

fn wrap<T: second::BaseTwo>(value: T) -> second::Fuse<T> {
    use second::ExtensionTwo;
    value.fuse()
}

fn wrap_first<T: first::BaseOne>(value: T) -> first::Fuse<T> {
    use first::ExtensionOne;
    value.fuse()
}

fn main() {
    println!("{} {}", wrap(Number(31)).0.0, wrap_first(FirstNumber(37)).0.0);
}
