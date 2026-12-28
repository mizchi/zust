// The written type of a `Self::` call's parameter gives the type of a local that is made before it.

// the call's result converted
mod into {
    use std::marker::PhantomData;
    struct Array<T, U>(T, PhantomData<U>);
    impl<T: Copy, U> Array<T, U> {
        fn make(s: &[T]) -> Self {
            Array(s[0], PhantomData)
        }
    }
    trait Params {
        type Size: Default + std::fmt::Debug;
    }
    struct Elem<M: Params>(u8, PhantomData<M>);
    impl<M: Params> Elem<M> {
        fn from_bytes(b: &Array<u8, M::Size>) -> Option<Self> {
            println!("{:?}", M::Size::default());
            Some(Elem(b.0, PhantomData))
        }
        fn from_slice(s: &[u8]) -> Option<Self> {
            let array = Array::make(s);
            Self::from_bytes(&array).into()
        }
    }
    struct F;
    impl Params for F {
        type Size = u16;
    }
    pub fn main() {
        println!("{:?}", Elem::<F>::from_slice(&[1, 2, 3, 4]).map(|e| e.0));
    }
}

// the call in a condition
mod condition {
    use std::marker::PhantomData;
    struct Array<T, U>(T, PhantomData<U>);
    impl<T: Copy, U> Array<T, U> {
        fn make(s: &[T]) -> Self {
            Array(s[0], PhantomData)
        }
    }
    trait Params {
        type Size: Default + std::fmt::Debug;
    }
    struct Elem<M: Params>(u8, PhantomData<M>);
    impl<M: Params> Elem<M> {
        fn from_bytes(b: &Array<u8, M::Size>) -> Option<Self> {
            println!("{:?}", M::Size::default());
            Some(Elem(b.0, PhantomData))
        }
        fn from_slice(s: &[u8]) -> Option<Self> {
            let array = Array::make(s);
            if Self::from_bytes(&array).is_some() { None } else { None }
        }
    }
    struct F;
    impl Params for F {
        type Size = u16;
    }
    pub fn main() {
        println!("{:?}", Elem::<F>::from_slice(&[1, 2, 3, 4]).map(|e| e.0));
    }
}

fn main() {
    into::main();
    condition::main();
}
