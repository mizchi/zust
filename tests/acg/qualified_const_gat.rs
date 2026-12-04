trait First { type Item<const N: usize>; }
trait Second { type Item<const N: usize>; }
struct Value;
impl First for Value { type Item<const N: usize> = [u8; N]; }
impl Second for Value { type Item<const N: usize> = [u16; N]; }
fn first() -> <Value as First>::Item<2> { [1u8; 2] }
fn second() -> <Value as Second>::Item<3> { [2u16; 3] }
fn main() {
    assert_eq!(first()[1], 1u8);
    assert_eq!(second()[2], 2u16);
    let bytes: [u8; 2] = with_trait_argument(3u8);
    let words: [u16; 2] = with_trait_argument(4u16);
    assert_eq!(bytes, [3u8; 2]);
    assert_eq!(words, [4u16; 2]);
}

trait Pick<T> { type Item<const N: usize>; }
impl<T> Pick<T> for Value { type Item<const N: usize> = [T; N]; }

fn with_trait_argument<T: Copy>(value: T) -> <Value as Pick<T>>::Item<2> {
    [value; 2]
}
