fn split<T>(slice: &[T], at: usize) -> Option<(&[T], &[T])> {
    slice.split_at_checked(at)
}

fn main() {
    let items = [3u8, 5, 7];
    for at in [0usize, 1, 3, 4, usize::MAX] {
        match split(&items, at) {
            Some((left, right)) => println!("{} {} {}", left.len(), right.len(), left.iter().sum::<u8>()),
            None => println!("out of bounds"),
        }
    }
    let from_array = items.split_at_checked(2).unwrap();
    let from_vec = vec![1, 2, 3];
    let (left, right) = from_vec.split_at_checked(2).unwrap();
    assert_eq!(from_array.0, &[3, 5]);
    assert_eq!(left, &[1, 2]);
    assert_eq!(right, &[3]);
    assert!(split::<u8>(&[], 0).is_some());
}
