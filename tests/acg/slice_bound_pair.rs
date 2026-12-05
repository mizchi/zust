use core::ops::Bound::{self, Excluded, Included, Unbounded};
use std::slice::SliceIndex;

fn from_slice(data: &[u8], bounds: (Bound<usize>, Bound<usize>)) -> &[u8] {
    &data[bounds]
}

fn from_slice_mut(data: &mut [u8], bounds: (Bound<usize>, Bound<usize>)) -> &mut [u8] {
    &mut data[bounds]
}

fn generic_slice<T, I: SliceIndex<[T]>>(data: &[T], bounds: I) -> &I::Output {
    &data[bounds]
}

fn main() {
    let mut data = [3u8, 4, 5, 6];
    println!("{:?}", from_slice(&data, (Included(1), Excluded(3))));
    println!("{:?}", from_slice(&data, (Unbounded, Included(2))));
    from_slice_mut(&mut data, (Excluded(0), Unbounded))[0] = 9;
    println!("{:?}", &data[(Included(2), Unbounded)]);
    println!("{:?}", data);
    assert!(data[(Included(2), Unbounded)] == [5, 6]);
    println!("{:?}", generic_slice(&data, (Included(1usize), Excluded(2usize))));
    let mut text = String::from("日本abc");
    println!("{}", &text[(Included(3), Excluded(6))]);
    let suffix: &mut str = &mut text[(Included(6), Unbounded)];
    suffix.make_ascii_uppercase();
    println!("{}", text);
}
