// #265: a module's const in an enum's discriminant and a const, `ffi::MZ_NO_FLUSH as isize` (flate2's mem.rs), the
// const itself a variant's discriminant
mod oxide {
    #[derive(Clone, Copy)]
    pub enum MZFlush { None = 0, Partial = 1, Sync = 2 }
}
mod ffi {
    use super::oxide::MZFlush;
    pub const MZ_NO_FLUSH: isize = MZFlush::None as isize;
    pub const MZ_SYNC_FLUSH: isize = MZFlush::Sync as isize;
}
#[derive(Clone, Copy, Debug)]
enum FlushCompress {
    None = ffi::MZ_NO_FLUSH as isize,
    Sync = ffi::MZ_SYNC_FLUSH as isize,
}
fn main() { println!("{:?} {} {}", FlushCompress::Sync, FlushCompress::None as i32, FlushCompress::Sync as i32); }
