use core::array::TryFromSliceError;
use core::convert::TryFrom;

struct Item(u8);

fn borrowed<T>(slice: &[T]) -> &[T; 2] {
    core::convert::TryFrom::try_from(slice).unwrap()
}

fn checked<T>(slice: &[T]) -> Result<&[T; 2], TryFromSliceError> {
    TryFrom::try_from(slice)
}

fn borrowed_mut<T>(slice: &mut [T]) -> &mut [T; 2] {
    TryFrom::try_from(slice).expect("two elements")
}

fn main() {
    let mut items = [Item(3), Item(7)];
    println!("{} {}", borrowed(&items)[1].0, checked(&items[..1]).is_err());
    borrowed_mut(&mut items)[0].0 = 9;
    println!("{}", items[0].0);
}
