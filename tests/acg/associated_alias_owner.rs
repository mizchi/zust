use std::marker::PhantomData;

enum Modulus {}
#[derive(Clone, Copy)]
enum Plain {}
#[derive(Clone, Copy)]
enum Encoded {}

struct Public<M, E>(u32, PhantomData<(M, E)>);
struct Elem<M, E>(u32, PhantomData<(M, E)>);
impl<M, E> Copy for Elem<M, E> {}
impl<M, E> Clone for Elem<M, E> {
    fn clone(&self) -> Self { *self }
}

impl<M, E> From<&Public<M, E>> for Elem<M, E> {
    fn from(value: &Public<M, E>) -> Self {
        Elem(value.0, PhantomData)
    }
}

impl<M, E> Elem<M, E> {
    fn zero() -> Self {
        Elem(0, PhantomData)
    }
}

type Scalar<E = Plain> = Elem<Modulus, E>;
type PublicScalar<E = Plain> = Public<Modulus, E>;

fn convert(value: &PublicScalar<Encoded>) -> Scalar<Encoded> {
    Scalar::from(value)
}

fn table(encoded: Scalar<Encoded>) -> [Scalar<Encoded>; 2] {
    let mut table = [Scalar::zero(); 2];
    table[1] = encoded;
    table
}

struct Pair<A, B>(A, B);

impl<A, B> Pair<A, B> {
    fn new(left: A, right: B) -> Self { Self(left, right) }
    fn into_right(self) -> B { self.1 }
}

impl<A: Default, B: Default> Pair<A, B> {
    fn empty() -> Self { Self(A::default(), B::default()) }
}

type Same<T = u8> = Pair<T, T>;
type Fixed<T = u8> = Pair<u32, T>;

#[derive(Default)]
struct Value<A, B>(A, B);
type Defaulted<T = bool> = Value<u8, T>;

struct Buffer<T, const N: usize>([T; N]);
impl<T, const N: usize> Buffer<T, N> {
    fn new(values: [T; N]) -> Self { Self(values) }
}
type Matrix<const N: usize = 3> = Buffer<[u16; N], N>;

fn main() {
    let input: PublicScalar<Encoded> = Public(7, PhantomData);
    let values = table(convert(&input));
    assert_eq!(values[0].0 + values[1].0, 7);

    let p: Pair<u16, u16> = Same::new(5u16, 6);
    assert_eq!(p.0 + p.1, 11);
    let make: fn(u32, u16) -> Pair<u32, u16> = Fixed::new;
    assert_eq!(Fixed::into_right(make(31, 13)), 13u16);
    let qualified: Pair<u32, u8> = <Fixed>::empty();
    assert_eq!(qualified.1, 0u8);
    let value: Defaulted<u16> = Defaulted::default();
    assert_eq!(value.1, 0u16);
    let matrix: Matrix<2> = Matrix::new([[1, 2], [3, 4]]);
    assert_eq!(matrix.0[1][1], 4u16);
    println!("ok");
}
