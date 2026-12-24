// A trait's default associated fn named like a std intrinsic, called through a type's path: `Block::zeroed()` of
// zip's `unsafe trait Pod { fn zeroed() -> Self { unsafe { mem::zeroed() } } }` is the trait's, a safe fn, not mem's.
use std::mem;

pub(crate) unsafe trait Pod: Copy + 'static {
    fn zeroed() -> Self {
        unsafe { mem::zeroed() }
    }
}

trait Make: Copy + Default {
    fn null() -> Self {
        Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Block {
    a: u32,
    b: u16,
}

unsafe impl Pod for Block {}
impl Make for Block {}

impl Block {
    fn fresh() -> Self {
        Self::zeroed()
    }
}

fn main() {
    let b = Block::zeroed();
    println!("{:?} {:?} {:?}", b, Block::fresh(), Block::null());
    let raw: u64 = unsafe { mem::zeroed() };
    println!("{raw}");
}
