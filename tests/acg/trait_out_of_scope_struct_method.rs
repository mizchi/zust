// A trait impl's method taking `self` is passed over where the calling module does not have the trait in scope, so a
// type's inherent `&self` method of the name is the call's (num-bigint's `BigUint::pow(&self, u32)` beside num-traits'
// `impl Pow<u8> for BigUint`, in a crate that does not import `Pow`, issue 898). A module that imports the trait gets
// the trait's method at the by-value step, before the inherent one at the autoref step; so does a prelude trait's
// impl, which every module has in scope (`IntoIterator` beside an inherent `into_iter(&self)`)
mod t {
    pub trait Pow<R> {
        type Output;
        fn pow(self, r: R) -> Self::Output;
    }
}
mod n {
    #[derive(Clone, Debug)]
    pub struct Big(pub u64);
    impl Big {
        pub fn pow(&self, e: u32) -> Big {
            Big(self.0.pow(e))
        }
    }
    impl crate::t::Pow<&Big> for Big {
        type Output = Big;
        fn pow(self, r: &Big) -> Big {
            Big(self.0 + r.0)
        }
    }
    impl crate::t::Pow<u8> for Big {
        type Output = Big;
        fn pow(self, r: u8) -> Big {
            Big(self.0 + r as u64 + 1000)
        }
    }
}
mod bag {
    pub struct Bag(pub Vec<u8>);
    impl Bag {
        pub fn into_iter(&self) -> usize {
            self.0.len()
        }
    }
    impl IntoIterator for Bag {
        type Item = u8;
        type IntoIter = std::vec::IntoIter<u8>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
}
mod uses_trait {
    use crate::t::Pow;
    pub fn run(b: crate::n::Big) -> crate::n::Big {
        b.pow(2u8)
    }
}
fn main() {
    let b = n::Big(3);
    println!("{:?}", b.pow(5));
    let c = b.clone().pow(2);
    println!("{:?} {:?}", c, b);
    println!("{:?}", uses_trait::run(b.clone()));
    println!("{:?}", (&b).pow(3));
    let items: Vec<u8> = bag::Bag(vec![4, 5]).into_iter().map(|x| x * 2).collect();
    println!("{:?} {}", items, (&bag::Bag(vec![1])).into_iter());
}
