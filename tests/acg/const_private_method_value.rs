// A constant built by a private const method, by value in another module
mod p {
    #[derive(Clone, Copy, Debug)]
    pub struct S { n: usize }
    pub const R: S = S::new(1).m(5);
    pub const Q: fn() -> S = || S::new(1).m(6);
    impl S {
        pub const fn new(n: usize) -> S { S { n } }
        const fn m(mut self, m: usize) -> S { let k = m; self.n = k; self }
    }
}
mod q { use super::p::*; pub fn r() -> S { R } pub fn q() -> S { Q() } }
fn main() { println!("{:?} {:?} {:?} {:?}", q::r(), q::q(), p::R, (p::Q)()); }
