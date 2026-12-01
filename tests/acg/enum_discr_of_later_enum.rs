// An enum's discriminant through a const of a variant of an enum declared after it (flate2's FlushCompress with
// miniz_oxide's MZFlush): that enum's discriminants first
mod ffi {
    pub use super::*;
    pub const MZ_NO_FLUSH: isize = MZFlush::None as isize;
    pub const MZ_FINISH: isize = MZFlush::Finish as isize;
}
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum FlushCompress {
    None = ffi::MZ_NO_FLUSH as isize,
    Finish = ffi::MZ_FINISH as isize,
    Next,
}
#[repr(i32)]
#[derive(Copy, Clone, Debug)]
pub enum MZFlush {
    None = 0,
    Partial = 1,
    Finish = 4,
}
fn main() {
    println!("{} {} {} {:?}", FlushCompress::None as i32, FlushCompress::Finish as i32, FlushCompress::Next as i32, MZFlush::Partial);
}
