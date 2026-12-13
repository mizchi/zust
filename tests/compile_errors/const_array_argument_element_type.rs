const fn copy<T: Copy, const N: usize>(mut array: [T; N], slice: &[T]) -> [T; N] {
    array[0] = slice[0];
    array
}

static WRONG: [i8; 2] = copy([0; 2], &[1u8]);

fn main() {
    assert_eq!(WRONG[0], 1);
}
