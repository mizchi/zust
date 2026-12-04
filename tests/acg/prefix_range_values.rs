use std::ops::RangeFull;

fn duplicate<T: Clone>(value: T) -> T {
    value.clone()
}

fn main() {
    assert_eq!([..2][0], ..2);
    let up_to = duplicate(..5);
    assert_eq!(up_to, ..5);
    let from = duplicate(3..);
    assert_eq!(format!("{:?} {:?} {:?} {:?}", up_to, ..=8, from, RangeFull), "..5 ..=8 3.. ..");
}
