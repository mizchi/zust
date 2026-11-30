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

fn main() {
    println!("{} {}", fixed(&A(1), &1u16), fixed(&A(1), &2u16));
    println!("{} {}", generic(&A(3), &3u16), generic(&A(3), &4u16));
    let a = [A(1), A(2)];
    println!("{} {} {}", slices(&a, &[1u16, 2]), slices(&a, &[1u16, 3]), slices(&a[..1], &[1u16, 2]));
    let x = V { v: vec![A(5), A(6)] };
    let y: V<u16> = V { v: vec![5, 6] };
    let z: V<u16> = V { v: vec![5] };
    println!("{} {} {}", x == y, x == z, x != z);
}
