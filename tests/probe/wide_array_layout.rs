use std::mem::{align_of, size_of};

fn main() {
    const COUNT: usize = 1 << 32;
    assert_eq!(size_of::<[u32; COUNT]>(), 17179869184);
    assert_eq!(align_of::<[u32; COUNT]>(), 4);
    assert_eq!(size_of::<[[u16; 1 << 32]; 2]>(), 17179869184);
    assert_eq!(size_of::<[u8; (1 << 47) - 1]>(), 140737488355327);
    assert_eq!(size_of::<[(); usize::MAX]>(), 0);
}
