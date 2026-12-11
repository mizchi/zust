use core::hint::{assert_unchecked, assert_unchecked as assume};

const fn width(n: usize) -> usize {
    unsafe {
        assert_unchecked(n > 0);
        assume(n < 8);
        n + 1
    }
}

struct Buffer([u8; width(3)]);

mod shadow {
    mod core {
        pub mod hint {
            pub const unsafe fn assert_unchecked(_condition: bool) -> usize {
                6
            }
        }
    }
    use self::core::hint::assert_unchecked;

    const fn width(n: usize) -> usize {
        unsafe { assert_unchecked(false) + n }
    }

    struct Buffer([u8; width(3)]);

    pub fn check() {
        let buffer = Buffer([0; 9]);
        assert_eq!(buffer.0.len(), 9);
    }
}

fn main() {
    shadow::check();
    let buffer = Buffer([0, 1, 2, 3]);
    assert_eq!(buffer.0.len(), 4);
}
