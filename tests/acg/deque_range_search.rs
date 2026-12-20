fn main() {
    let mut q = std::collections::VecDeque::from(vec![1, 2, 3, 4]);
    q.rotate_left(1);
    println!("{q:?}");
    q.rotate_right(1);
    println!("{:?}", q.range(1..3).collect::<Vec<_>>());
    println!("{:?}", q.binary_search(&2));
    println!("{:?}", q.split_off(1));
    println!("{}", [1, 2, 3].iter().peekable().len());
    let mut q = std::collections::VecDeque::from([2, 4, 6, 8]);
    for n in q.range_mut(1..=2) {
        *n += 1;
    }
    println!(
        "{q:?} {:?} {:?}",
        q.binary_search_by(|n| n.cmp(&7)),
        q.binary_search_by_key(&6, |n| *n)
    );
    let mut it = [1, 2].iter().peekable();
    it.peek();
    println!("{} {:?}", it.len(), it.next());
}
