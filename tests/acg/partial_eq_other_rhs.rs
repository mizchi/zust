// `T: PartialEq<U>` for different T and U: a program's `impl PartialEq<u16> for A` meets the bound (it was only asked
// by the trait's name, which a bound with an argument never matched), and slices of the two compare element by
// element, as std's `impl<A: PartialEq<B>, B> PartialEq<[B]> for [A]` (allocator-api2's `self[..] == other[..]`).
struct A(u8);

impl PartialEq<u16> for A {
    fn eq(&self, o: &u16) -> bool {
        self.0 as u16 == *o
    }
}

struct V<T> {
    v: Vec<T>,
}

impl<T> core::ops::Deref for V<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.v
    }
}

impl<T, U> PartialEq<V<U>> for V<T>
where
    T: PartialEq<U>,
{
    fn eq(&self, other: &V<U>) -> bool {
        self[..] == other[..]
    }
}

fn fixed<T: PartialEq<u16>>(a: &T, b: &u16) -> bool {
    a == b
}

fn generic<T: PartialEq<U>, U>(a: &T, b: &U) -> bool {
    a == b
}

fn slices<T: PartialEq<U>, U>(a: &[T], b: &[U]) -> bool {
    *a == *b
}

trait Short {}
trait Long {}
struct Kind;
impl Short for Kind {}

struct Number<T>(u16, std::marker::PhantomData<T>);
impl<T: Short> PartialEq<u16> for Number<T> {
    fn eq(&self, rhs: &u16) -> bool {
        self.0 == *rhs
    }
}
impl<T: Long> PartialEq<u32> for Number<T> {
    fn eq(&self, rhs: &u32) -> bool {
        u32::from(self.0) == *rhs
    }
}

struct OverlappingHeader<T, U>(u16, std::marker::PhantomData<(T, U)>);
impl<T: Long, U> PartialEq<u16> for OverlappingHeader<T, U> {
    fn eq(&self, rhs: &u16) -> bool {
        self.0 != *rhs
    }
}
impl<U> PartialEq<u16> for OverlappingHeader<Kind, U> {
    fn eq(&self, rhs: &u16) -> bool {
        self.0 == *rhs
    }
}

fn main() {
    println!("{} {}", fixed(&A(1), &1u16), fixed(&A(1), &2u16));
    println!("{} {}", generic(&A(3), &3u16), generic(&A(3), &4u16));
    let a = [A(1), A(2)];
    println!("{} {} {}", slices(&a, &[1u16, 2]), slices(&a, &[1u16, 3]), slices(&a[..1], &[1u16, 2]));
    let x = V { v: vec![A(5), A(6)] };
    let y: V<u16> = V { v: vec![5, 6] };
    let z: V<u16> = V { v: vec![5] };
    println!("{} {} {}", x == y, x == z, x != z);
    let number = Number::<Kind>(258, std::marker::PhantomData);
    println!("{} {}", number == 258, number == 257);
    let header = OverlappingHeader::<Kind, ()>(258, std::marker::PhantomData);
    println!("{} {} {}", header == 258, header == 258u16, header == 257);
}
