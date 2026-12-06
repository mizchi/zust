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
impl Clone for Data<u8, One> {
    fn clone(&self) -> Self { Self(self.0) }
}
impl Copy for Data<u8, One> {}
impl std::ops::Deref for Data<u8, One> {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
struct Frame(u8);
impl From<&[u8]> for Frame {
    fn from(bytes: &[u8]) -> Self { Self(bytes[0] + 1) }
}
impl From<Data<u8, One>> for Frame {
    fn from(data: Data<u8, One>) -> Self { Self(data.0[0]) }
}
trait State: Sized { type Count: Size; fn bytes(&self) -> Serialized<Self>; }
type Serialized<T> = Data<u8, <T as State>::Count>;
impl State for u8 {
    type Count = One;
    fn bytes(&self) -> Serialized<Self> { self.to_le_bytes().into() }
}
fn read(data: &Serialized<u8>) -> u8 { u8::from_le_bytes((*data).into()) }
fn main() {
    let v = 7u8.bytes();
    let b: [u8; 1] = v.into();
    assert_eq!(read(&v), 7);
    let other: [u8; 1] = Other.into();
    println!("{} {}", b[0], other[0]);
    let frame: Frame = v.into();
    let from_slice: Frame = (&*v).into();
    println!("{} {}", frame.0, from_slice.0);
}
