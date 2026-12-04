trait Factory {
    type Output<T, const N: usize>;
    fn fill<const N: usize>(&self, value: u8) -> Self::Output<u8, N>;
    fn fixed(&self) -> Self::Output<u8, 3>;
}

impl Factory for () {
    type Output<T, const N: usize> = [T; N];
    fn fill<const N: usize>(&self, value: u8) -> Self::Output<u8, N> {
        [value; N]
    }
    fn fixed(&self) -> Self::Output<u8, 3> {
        [1, 2, 3]
    }
}

fn main() {
    let four = ().fill::<4>(7);
    assert_eq!(four, [7; 4]);
    let empty = ().fill::<0>(8);
    assert_eq!(empty, [0u8; 0]);
    assert_eq!(().fixed(), [1, 2, 3]);
}
