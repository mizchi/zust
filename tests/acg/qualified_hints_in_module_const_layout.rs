#![allow(dead_code)]

mod guard {
    use core::hint::assert_unchecked as verified;

    pub const fn assumed(flag: bool) -> bool {
        unsafe { verified(flag) };
        flag
    }

    pub struct Early([u8; assumed(true) as usize]);
}

mod local {
    mod core {
        pub mod hint {
            pub const unsafe fn assert_unchecked(flag: bool) -> bool {
                !flag
            }
        }
    }

    use self::core::hint::assert_unchecked;

    pub const fn shadowed() -> bool {
        unsafe { assert_unchecked(false) }
    }
}

type Late = [u8; guard::assumed(true) as usize];
type Shadowed = [u8; local::shadowed() as usize];

fn main() {
    assert_eq!(core::mem::size_of::<guard::Early>(), 1);
    assert_eq!(core::mem::size_of::<Late>(), 1);
    assert_eq!(core::mem::size_of::<Shadowed>(), 1);
}
