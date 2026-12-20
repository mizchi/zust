// `v.split_at_mut(n)` of a `vec![0; n]` (dioxus-core's longest-increasing-subsequence buffers): the halves are
// slices of the vector's elements, so a later use as `&mut [usize]` types the literal
fn lis(predecessors: &mut [usize], starts: &mut [usize]) {
    predecessors[0] = usize::MAX;
    starts[1] = 7;
}

fn main() {
    let n = 3;
    let mut allocation = vec![0; n * 2];
    let (predecessors, starts) = allocation.split_at_mut(n);
    lis(predecessors, starts);
    println!("{:?}", allocation);
    let mut words = vec![0; 4];
    let first = words.split_at_mut(1).0;
    first[0] = u64::MAX;
    println!("{:?}", words);
}
