fn add(value: i64, offset: u64) -> Option<i64> {
    value.checked_add_unsigned(offset)
}

fn sub(value: &i64, offset: u64) -> Option<i64> {
    value.checked_sub_unsigned(offset)
}

fn main() {
    assert_eq!(add(i64::MIN, u64::MAX), Some(i64::MAX));
    assert_eq!(add(-1, 1u64 << 63), Some(i64::MAX));
    assert_eq!(add(0, 1u64 << 63), None);
    assert_eq!(add(i64::MAX, 1), None);
    assert_eq!(sub(&i64::MAX, u64::MAX), Some(i64::MIN));
    assert_eq!(sub(&0, 1u64 << 63), Some(i64::MIN));
    assert_eq!(sub(&-1, 1u64 << 63), None);
    assert_eq!(sub(&i64::MIN, 1), None);

    assert_eq!(i8::checked_add_unsigned(-128, 255), Some(127));
    assert_eq!(i8::checked_sub_unsigned(126, 255), None);
    assert_eq!(i128::MIN.checked_add_unsigned(u128::MAX), Some(i128::MAX));
    assert_eq!(i128::MIN.checked_sub_unsigned(1), None);
}
