use core::mem::MaybeUninit;
#[derive(Copy, Clone)]
struct Wire;
trait VectorDecode: Sized {
    type Abi;
    fn read(input: Self::Abi) -> Box<[Self]>;
}
trait Decode {
    type Abi;
    fn decode(input: Self::Abi) -> Self;
}
impl<T: VectorDecode> Decode for Box<[T]> {
    type Abi = <T as VectorDecode>::Abi;
    fn decode(input: Self::Abi) -> Self { T::read(input) }
}
macro_rules! vector {
    ($item:ty) => {
        impl VectorDecode for $item {
            type Abi = Wire;
            fn read(_: Wire) -> Box<[$item]> { Vec::<$item>::new().into_boxed_slice() }
        }
    };
}
vector!(MaybeUninit<u8>);
vector!(MaybeUninit<i8>);
fn main() {
    assert!(Box::<[MaybeUninit<i8>]>::decode(Wire).is_empty());
    assert!(Box::<[MaybeUninit<u8>]>::decode(Wire).is_empty());
}
