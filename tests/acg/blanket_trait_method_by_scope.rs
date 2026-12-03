mod a {
    pub mod util {
        pub struct Id(pub u8);
        pub struct W<I>(I, u8);
        impl<I: Iterator> Iterator for W<I> { type Item = (Id, I::Item); fn next(&mut self) -> Option<Self::Item> { let x = self.0.next()?; self.1 += 1; Some((Id(self.1), x)) } }
        pub(crate) trait Ext: Iterator { fn with_ids(self) -> W<Self> where Self: Sized { W(self, 0) } }
        impl<I: Iterator> Ext for I {}
    }
    pub fn run() -> u8 { use crate::a::util::Ext; let mut s = 0; for (id, x) in [1u8, 2].iter().with_ids() { let i: util::Id = id; s += i.0 * x; } s }
}
mod b {
    pub mod util {
        pub struct Id(pub u32);
        pub struct W<I>(I, u32);
        impl<I: Iterator> Iterator for W<I> { type Item = (Id, I::Item); fn next(&mut self) -> Option<Self::Item> { let x = self.0.next()?; self.1 += 10; Some((Id(self.1), x)) } }
        pub(crate) trait Ext: Iterator { fn with_ids(self) -> W<Self> where Self: Sized { W(self, 0) } }
        impl<I: Iterator> Ext for I {}
    }
    pub struct B;
    impl B {
        pub fn run(&self, ps: &[u32]) -> u32 {
            use crate::b::util::Ext;
            let mut s = 0;
            for (id, x) in ps.iter().with_ids() { let i: util::Id = id; s += i.0 * x; }
            s
        }
    }
}
mod c {
    pub trait Pick { fn pick(&self) -> u8; }
    impl<T> Pick for T { fn pick(&self) -> u8 { 3 } }
    pub fn run() -> impl core::fmt::Debug { ().pick() }
}
mod d {
    pub trait Pick { fn pick(&self) -> u16; }
    impl<T> Pick for T { fn pick(&self) -> u16 { 31 } }
    pub fn run() -> impl core::fmt::Debug { ().pick() }
}
fn main() {
    println!("{} {}", a::run(), b::B.run(&[1, 2]));
    println!("{:?} {:?}", c::run(), d::run());
}
