use std::marker::PhantomData;

mod raw {
    use std::marker::PhantomData;

    pub struct Elem<M, E> {
        pub inner: u32,
        pub marker: PhantomData<(M, E)>,
    }

    pub struct Pair<T, U> {
        pub left: T,
        pub right: U,
    }
}

enum Space {}
enum Encoded {}
enum Plain {}
type Scalar<E = Plain> = raw::Elem<Space, E>;
type Element<E> = raw::Elem<Space, E>;

fn convert(from: &Scalar<Plain>) -> Element<Encoded> {
    Element { inner: from.inner + 1, marker: PhantomData }
}

fn decode(from: &Element<Encoded>) -> Scalar {
    Scalar { inner: from.inner + 1, marker: PhantomData }
}

mod aliases {
    pub type Flip<T, U = u16> = super::raw::Pair<U, T>;
    pub type Nested<T> = Flip<T, Option<T>>;
}

fn same<T>(pair: raw::Pair<T, T>) -> T {
    pair.right
}

fn main() {
    let scalar = Scalar { inner: 7, marker: PhantomData };
    assert_eq!(decode(&convert(&scalar)).inner, 9);

    let flipped = aliases::Flip::<u8> { left: 1200, right: 6 };
    let nested = aliases::Nested { left: Some(11), right: 9u8 };
    let nested: aliases::Nested<u8> = aliases::Nested { right: 19, ..nested };
    assert_eq!(flipped.left, 1200u16);
    assert_eq!(flipped.right, 6u8);
    assert_eq!(nested.left, Some(11u8));
    assert_eq!(nested.right, 19u8);

    type Same<T> = raw::Pair<T, T>;
    assert_eq!(same(Same { left: 2u16, right: 4 }), 4u16);

    type Dependent<T, U = T> = raw::Pair<U, T>;
    let dependent = Dependent::<Option<_>> { left: None, right: Some(23u8) };
    assert_eq!(dependent.left, None::<u8>);
    assert_eq!(dependent.right, Some(23u8));

    struct Bytes<T, const N: usize> { data: [T; N] }
    type Words<const N: usize> = Bytes<u16, N>;
    let words = Words::<2> { data: [4, 6] };
    assert_eq!(words.data[1], 6u16);

    // A bare constructor can infer an argument different from the alias's default.
    let encoded: Scalar<Encoded> = Scalar { inner: 31, marker: PhantomData };
    println!("{}", encoded.inner);
}
