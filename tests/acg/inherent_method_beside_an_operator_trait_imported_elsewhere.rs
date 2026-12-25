// An inherent method beside a std operator trait's of the same name, which one module imports and another does not
// (crypto-bigint's `modulus.shr(k)` of `BoxedUint::shr(&self, u32)` through a `&NonZero<BoxedUint>`, in a module
// that does not import `Shr`): where the trait is not in scope, the inherent method; where it is, rustc's probe order
mod m {
    use core::ops::{Deref, Shr};
    #[derive(Debug)]
    pub struct B(pub Vec<u64>);
    impl B {
        pub fn shr(&self, k: u32) -> B {
            B(self.0.iter().map(|x| x >> k).collect())
        }
    }
    impl Shr<u32> for B {
        type Output = B;
        fn shr(self, k: u32) -> B {
            B(self.0.into_iter().map(|x| x << k).collect())
        }
    }
    impl Shr<u32> for &B {
        type Output = B;
        fn shr(self, k: u32) -> B {
            B(self.0.iter().map(|x| x << (k + 1)).collect())
        }
    }
    pub struct NonZero<T>(pub T);
    impl<T> Deref for NonZero<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    // (the trait in scope: a value's `shr` is the trait's, by value, and a reference's the inherent one)
    pub fn here(b: B) -> (B, B) {
        let r = (&b).shr(1);
        (r, b.shr(1))
    }
}
mod n {
    use super::m::{B, NonZero};
    // (the trait not in scope: the inherent method, through the deref)
    pub fn through(m: &NonZero<B>) -> B {
        let k = m.0 .0.len() as u32 - 1;
        m.shr(k)
    }
    pub fn by_value(b: B) -> B {
        b.shr(2)
    }
}
fn main() {
    let z = m::NonZero(m::B(vec![8, 4]));
    println!("{:?}", n::through(&z));
    println!("{:?}", n::by_value(m::B(vec![16, 32])));
    println!("{:?}", m::here(m::B(vec![2, 6])));
    println!("{:?}", m::B(vec![1]) >> 3);
}
