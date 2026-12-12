// Scalar extension methods chosen by the traits imported where the call is written: the opaque return's inference
// sees the same choice as the body, a generic trait's impls are still chosen by the expected result, a std prelude
// trait's method at an earlier receiver step wins, and a `&mut self` method of the imported trait is the one called.
mod pick {
    pub trait Pick { fn pick(self) -> u8; }
    impl<T: Copy> Pick for T { fn pick(self) -> u8 { 8 } }
    pub mod hidden {
        pub trait PickWide { fn pick(self) -> u16; }
        impl PickWide for u32 { fn pick(self) -> u16 { 16 } }
    }
}

fn opaque() -> impl std::fmt::Debug {
    use pick::Pick;
    1u32.pick()
}

mod convert {
    pub trait Convert<T> { fn convert(self) -> T; }
    impl Convert<u8> for u32 { fn convert(self) -> u8 { 8 } }
    impl Convert<u16> for u32 { fn convert(self) -> u16 { 16 } }
    pub mod other {
        pub trait Other { fn convert(&self) -> i64; }
        impl<T> Other for T { fn convert(&self) -> i64 { 99 } }
    }
}

fn overloads() -> (u8, u16) {
    use convert::Convert;
    (5u32.convert(), 5u32.convert())
}

mod into {
    pub trait Ext { fn into(&self) -> u8; }
    impl<T> Ext for T { fn into(&self) -> u8 { 7 } }
    pub mod hidden {
        pub trait Concrete { fn into(self) -> u8; }
        impl Concrete for u8 { fn into(self) -> u8 { 3 } }
    }
}

#[allow(unused_imports)]
fn std_into() -> u8 {
    use into::Ext;
    1u8.into()
}

mod touch {
    pub trait Touch { fn touch(&mut self, by: u32) -> u32; }
    impl<T: Default> Touch for T {
        fn touch(&mut self, by: u32) -> u32 {
            *self = T::default();
            by + 2
        }
    }
    pub mod hidden {
        pub trait Bump { fn touch(&mut self, by: u32) -> u32; }
        impl Bump for u32 {
            fn touch(&mut self, by: u32) -> u32 {
                *self += by;
                1
            }
        }
    }
}

fn mutable() -> (u32, u32, u32, u32) {
    use touch::Touch;
    let mut x = 5u32;
    let r = x.touch(x);
    let mut y = 7u32;
    let p = &mut y;
    let s = p.touch(3);
    (r, x, s, y)
}

mod loan {
    pub trait Loan { fn loan(&self) -> &u32; }
    impl Loan for u32 { fn loan(&self) -> &u32 { self } }
    pub mod hidden {
        pub trait Lend { fn loan(&self) -> &Self; }
        impl<T> Lend for T { fn loan(&self) -> &Self { self } }
    }
}

fn borrowed<'a>(x: &'a u32) -> &'a u32 {
    use loan::Loan as _;
    (*x).loan()
}

fn main() {
    println!("{:?}", opaque());
    println!("{:?}", overloads());
    println!("{}", std_into());
    println!("{:?}", mutable());
    println!("{}", borrowed(&3));
}
