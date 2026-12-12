mod conversions {
    pub mod sealed {
        pub trait Integer {}
        impl Integer for u32 {}

        pub trait NarrowTo<T> {
            fn narrow(self) -> T;
        }

        impl NarrowTo<u8> for u32 {
            fn narrow(self) -> u8 { self as u8 }
        }

        impl NarrowTo<u16> for u32 {
            fn narrow(self) -> u16 { self as u16 }
        }
    }

    pub trait Narrow: sealed::Integer {
        fn narrow<T>(self) -> T where Self: sealed::NarrowTo<T>;
    }

    impl<S: sealed::Integer> Narrow for S {
        fn narrow<T>(self) -> T where S: sealed::NarrowTo<T> {
            sealed::NarrowTo::narrow(self)
        }
    }

    pub mod prelude {
        pub use super::Narrow;
    }
}

use conversions::prelude::*;

mod local_import {
    pub fn convert(value: &u32) -> u8 {
        use crate::conversions::Narrow as _;
        value.narrow::<u8>()
    }
}

fn main() {
    let byte = 257u32.narrow::<u8>();
    let word = 257u32.narrow::<u16>();
    assert_eq!(byte.count_ones(), 1);
    assert_eq!(word, 257u16);
    assert_eq!(local_import::convert(&257u32), 1u8);
    assert_eq!(Narrow::narrow::<u8>(257u32), 1u8);
}
