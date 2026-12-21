// An impl for a type alias of a slice or an array (serde_with 3.25.0's `type Slice<T> = [T]; impl<T, U>
// SerializeAs<Slice<T>> for Slice<U>`): the impl of the sequence, as one written `[U]`
type Slice<T> = [T];
type Arr = [u8; 2];

trait As<T: ?Sized> {
    fn f(x: &T) -> usize;
}
impl<T, U> As<Slice<T>> for Slice<U> {
    fn f(x: &Slice<T>) -> usize { x.len() }
}

trait Sum {
    fn sum_all(&self) -> u32;
}
impl Sum for Arr {
    fn sum_all(&self) -> u32 { self.iter().map(|&x| x as u32).sum() }
}
impl<T: Copy + Into<u32>> Sum for Slice<T> {
    fn sum_all(&self) -> u32 { self.iter().map(|&x| x.into()).sum() }
}

fn main() {
    println!("{}", <Slice<u16> as As<Slice<u8>>>::f(&[1u8, 2][..]));
    let a: Arr = [1, 2];
    let v = vec![3u16, 4];
    println!("{} {} {}", a.sum_all(), v[..].sum_all(), <Slice<u16> as Sum>::sum_all(&v));
}
