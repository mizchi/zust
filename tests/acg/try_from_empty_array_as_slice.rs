// `<&[T; N]>::try_from(..)` of an array's `as_slice()`: an empty array takes its elements from the written array
// (hybrid-array's way to make a TryFromSliceError), and the call's Result is the written one's
use std::array::TryFromSliceError;

fn check_len<T>(slice: &[T], n: usize) -> Result<(), TryFromSliceError> {
    if slice.len() == n {
        Ok(())
    } else {
        <&[T; 1]>::try_from([].as_slice()).map(|_| ())
    }
}

fn main() {
    println!("{:?}", check_len(&[1u8, 2], 2));
    println!("{:?}", check_len(&[1u8, 2], 3).is_err());
    println!("{}", check_len(&["a"], 0).unwrap_err());
    let e: Result<&[u16; 2], _> = <&[u16; 2]>::try_from([7u16, 8, 9].as_slice());
    println!("{:?}", e.is_err());
    let f = <&[u16; 3]>::try_from([7u16, 8, 9].as_slice()).unwrap();
    println!("{:?}", f);
}
