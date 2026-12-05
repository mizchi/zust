use std::collections::TryReserveError;

fn show(error: &TryReserveError) {
    println!("{}", error);
    println!("{:?}", error);
}

fn main() {
    let mut values = vec![17u16, 4];
    let old_capacity = values.capacity();
    show(&values.try_reserve(usize::MAX).unwrap_err());
    show(&values.try_reserve_exact(isize::MAX as usize).unwrap_err());
    assert_eq!(values.capacity(), old_capacity);
    assert_eq!(values, vec![17, 4]);
    values.try_reserve_exact(8).unwrap();
    assert!(values.capacity() >= 10);
    values.push(9);
    println!("{:?}", values);
}
