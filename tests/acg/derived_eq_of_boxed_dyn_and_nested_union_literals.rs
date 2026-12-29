// A derived `PartialEq` over a `Box<dyn Trait>` field where the crate implements `PartialEq<dyn Trait> for dyn Trait`,
// and literals in nested tuples that the impl of a generic struct types.

mod boxed_dyn {
    use std::fmt::Debug;
    trait Persist: Debug {
        fn eq(&self, other: &dyn Persist) -> bool;
        fn box_clone(&self) -> Box<dyn Persist>;
        fn as_any(&self) -> &dyn std::any::Any;
    }
    impl<'a, 'b> PartialEq<dyn Persist + 'b> for dyn Persist + 'a {
        fn eq(&self, other: &(dyn Persist + 'b)) -> bool {
            Persist::eq(self, other)
        }
    }
    impl Clone for Box<dyn Persist> {
        fn clone(&self) -> Self {
            self.box_clone()
        }
    }
    #[derive(Debug, Clone, PartialEq)]
    struct Mem(u32);
    impl Persist for Mem {
        fn eq(&self, other: &dyn Persist) -> bool {
            other.as_any().downcast_ref::<Self>().map_or(false, |x| x == self)
        }
        fn box_clone(&self) -> Box<dyn Persist> {
            Box::new(self.clone())
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Config {
        pub cases: u32,
        pub fp: Option<Box<dyn Persist>>,
    }
    pub fn main() {
        let a = Config {
            cases: 1,
            fp: Some(Box::new(Mem(3))),
        };
        let b = Config {
            cases: 1,
            fp: Some(Box::new(Mem(4))),
        };
        println!("{} {} {:?}", a == a.clone(), a == b, a);
    }
}

mod union_literals {
    use std::sync::Arc;
    pub trait St {
        type V;
        fn w(&self) -> Vec<u32>;
        fn bx(self) -> Box<dyn St<V = Self::V>>
        where
            Self: Sized + 'static,
        {
            Box::new(self)
        }
    }
    #[derive(Debug, Clone)]
    pub struct R(u8);
    impl St for R {
        type V = u8;
        fn w(&self) -> Vec<u32> {
            vec![self.0 as u32]
        }
    }
    pub type WA<T> = (u32, Arc<T>);
    pub struct TU<T>(T);
    impl<T> TU<T> {
        pub fn new(t: T) -> Self {
            TU(t)
        }
    }
    impl<A: St, B: St<V = A::V>> St for TU<(WA<A>, WA<B>)> {
        type V = A::V;
        fn w(&self) -> Vec<u32> {
            let mut v = vec![(self.0).0.0, (self.0).1.0];
            v.extend((self.0).0.1.w());
            v.extend((self.0).1.1.w());
            v
        }
    }
    pub fn main() {
        println!(
            "{:?}",
            TU::new((
                (1, Arc::new(R(3))),
                (6, Arc::new(TU::new(((7, Arc::new(R(8))), (9, Arc::new(R(10)))))))
            ))
            .bx()
            .w()
        );
        println!(
            "{:?}",
            TU::new((
                (1, Arc::new(TU::new(((2, Arc::new(R(3))), (4, Arc::new(R(5))))))),
                (6, Arc::new(R(5)))
            ))
            .bx()
            .w()
        );
        println!(
            "{:?}",
            TU::new((
                (1, Arc::new(TU::new(((2, Arc::new(R(3))), (4, Arc::new(R(5))))))),
                (6, Arc::new(TU::new(((7, Arc::new(R(8))), (9, Arc::new(R(10)))))))
            ))
            .bx()
            .w()
        );
    }
}

fn main() {
    boxed_dyn::main();
    union_literals::main();
}
