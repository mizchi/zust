mod bytes {
    trait Properties: Sized {
        const CHECK: bool = core::mem::size_of::<Self>() == 1;
    }
    impl<T> Properties for T {}
    pub fn test<T>() -> bool { T::CHECK }
}
mod empty {
    trait Properties: Sized {
        const CHECK: bool = core::mem::size_of::<Self>() == 0;
    }
    impl<T> Properties for T {}
    pub fn test<T>() -> bool { T::CHECK }
}
fn main() { println!("{} {}", bytes::test::<u8>(), empty::test::<u8>()); }
