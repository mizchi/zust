use std::slice::ChunksExactMut;

fn slices(values: &mut [i32]) -> ChunksExactMut<'_, i32> {
    values.chunks_exact_mut(2)
}

fn length<I: ExactSizeIterator>(i: &I) -> usize {
    i.len()
}

fn take_last<'a, I: DoubleEndedIterator<Item = &'a mut [i32]>>(i: &mut I) -> Option<&'a mut [i32]> {
    i.next_back()
}

fn main() {
    let mut values = [1, 2, 3, 4, 5, 6, 7];
    let mut pieces = slices(&mut values);
    println!("{} {:?}", length(&pieces), pieces.size_hint());
    let first = pieces.next().unwrap();
    let last = take_last(&mut pieces).unwrap();
    first[0] += 10;
    last[1] += 20;
    let middle = pieces.next().unwrap();
    middle[1] += 30;
    println!("{} {} {}", pieces.len(), pieces.next().is_none(), pieces.next_back().is_none());
    pieces.into_remainder()[0] += 40;
    println!("{:?}", values);
}
