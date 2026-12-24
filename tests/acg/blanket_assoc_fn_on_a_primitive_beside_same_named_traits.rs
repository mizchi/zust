mod a {
    pub trait Sealed {
        fn tag(&self) -> u8 {
            1
        }
    }
    impl Sealed for super::Word {}
}
mod b {
    pub trait Sealed {
        fn tag(&self) -> u8 {
            2
        }
    }
    impl Sealed for super::Word {}
}
pub struct Word(u32);
pub trait Prim: Default + Copy {}
impl Prim for u32 {}
impl Prim for u64 {}
pub trait Abi {
    fn join(p: u32) -> Self;
}
impl<T: Prim + From<u32>> Abi for T {
    fn join(p: u32) -> Self {
        T::from(p + 1)
    }
}
pub trait Decode {
    type Abi: Abi;
    fn from_abi(a: Self::Abi) -> Self;
}
impl Decode for Word {
    type Abi = u32;
    fn from_abi(a: u32) -> Self {
        Word(a * 10)
    }
}
fn decode<T: Decode>(p: u32) -> T {
    T::from_abi(T::Abi::join(p))
}
fn main() {
    use a::Sealed;
    let w: Word = decode(4);
    println!("{} {}", w.0, w.tag());
    println!("{} {}", u32::join(7), u64::join(8));
}
