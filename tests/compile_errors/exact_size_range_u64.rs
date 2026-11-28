// std's ExactSizeIterator of Range is for u8, u16, u32, usize, i8, i16, i32 and isize only: a `Range<u64>`'s length
// may not fit in a usize
fn exact<I: ExactSizeIterator>(i: I) -> usize {
    i.len()
}

fn main() {
    println!("{}", exact(0u32..5));
    println!("{}", exact(0u64..5));
}
