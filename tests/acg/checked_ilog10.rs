fn signed(n: &i128) -> Option<u32> {
    n.checked_ilog10()
}

fn main() {
    for n in [i128::MIN, -1, 0, 1, 9, 10, 99, 100, i128::MAX] {
        println!("{:?}", signed(&n));
    }
    let values = [0u128, 1, 100000000000000000000u128, u128::MAX];
    for n in values {
        println!("{:?}", n.checked_ilog10());
    }
    let small = 100u8;
    let narrow: Option<u32> = small.checked_ilog10();
    assert_eq!(narrow, Some(2));
    assert_eq!(0u16.checked_ilog10().unwrap_or(0), 0);
    assert_eq!(isize::MIN.checked_ilog10(), None);
}
