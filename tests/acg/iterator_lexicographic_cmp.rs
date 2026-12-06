use std::cmp::Ordering;

fn rank(left: &[u8], right: &[u8]) -> Ordering {
    left.iter().copied().cmp(right.iter().copied())
}
fn main() {
    println!("{:?} {:?} {:?}", rank(&[1, 2], &[1, 3]), rank(&[1, 2], &[1, 2]), rank(&[1, 2], &[1]));
}
