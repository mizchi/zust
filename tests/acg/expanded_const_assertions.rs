macro_rules! asserted {
    ($condition:expr) => {{
        unsafe { core::hint::assert_unchecked($condition) };
        $condition
    }};
}

mod guard {
    pub const fn assumed(flag: bool) -> bool {
        asserted!(flag)
    }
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

type Checked = [u8; guard::assumed(true) as usize];
type Shadowed = [u8; local::shadowed() as usize];

fn main() {
    assert_eq!(core::mem::size_of::<Checked>(), 1);
    assert_eq!(core::mem::size_of::<Shadowed>(), 1);
}
