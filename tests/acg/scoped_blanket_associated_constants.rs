mod bytes {
    pub trait Properties: Sized {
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
    pub fn bounded<T: crate::bytes::Properties>() -> bool { T::CHECK }
}
mod choice {
    pub trait Has<T> { const VALUE: u8; }
    impl<T> Has<u8> for T { const VALUE: u8 = 11; }
    impl<T> Has<u16> for T { const VALUE: u8 = 22; }
}
mod caller {
    trait Has { const VALUE: u8 = 33; }
    impl<T> Has for T {}
    pub fn bounded<T: crate::choice::Has<u8>>() -> u8 { T::VALUE }
}
fn main() {
    println!("{} {} {}", bytes::test::<u8>(), empty::test::<u8>(), empty::bounded::<u8>());
    println!("{}", caller::bounded::<u32>());
}
