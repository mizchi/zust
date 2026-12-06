trait Size {
    type Storage<T>;
}
struct One;
impl Size for One {
    type Storage<T> = [T; 1];
}
struct Data<T, N: Size>(N::Storage<T>);
impl<T, N, const LEN: usize> From<[T; LEN]> for Data<T, N>
where N: Size<Storage<T> = [T; LEN]>,
{
    fn from(array: [T; LEN]) -> Self { Self(array) }
}
impl<T, N, const LEN: usize> From<Data<T, N>> for [T; LEN]
where N: Size<Storage<T> = [T; LEN]>,
{
    fn from(data: Data<T, N>) -> Self { data.0 }
}
struct Other;
impl From<Other> for [u8; 1] {
    fn from(_: Other) -> Self { [9] }
}
trait State: Sized { type Count: Size; fn bytes(&self) -> Serialized<Self>; }
type Serialized<T> = Data<u8, <T as State>::Count>;
impl State for u8 {
    type Count = One;
    fn bytes(&self) -> Serialized<Self> { self.to_le_bytes().into() }
}
fn main() {
    let v = 7u8.bytes();
    let b: [u8; 1] = v.into();
    let other: [u8; 1] = Other.into();
    println!("{} {}", b[0], other[0]);
}
