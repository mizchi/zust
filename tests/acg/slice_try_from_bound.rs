fn array_from_slice<'a, T: Copy, U: TryFrom<&'a [T]>>(slice: &'a [T]) -> Option<U> {
    slice.try_into().ok()
}

fn main() {
    let values = [9u16, 4];
    assert_eq!(array_from_slice::<_, [u16; 2]>(&values), Some([9, 4]));
    assert_eq!(array_from_slice::<_, [u16; 1]>(&values), None);
    assert_eq!(array_from_slice::<_, [u16; 0]>(&values[..0]), Some([]));
}
