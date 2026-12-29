mod codec {
    use std::ops::{Index, IndexMut};

    pub trait Identifier {
        fn index(&self) -> usize;
        fn index_mut(&mut self) -> usize;
    }

    #[derive(Clone, Copy)]
    pub struct Id(pub usize);
    impl Identifier for Id {
        fn index(&self) -> usize { self.0 }
        fn index_mut(&mut self) -> usize { self.0 }
    }

    pub struct Rows(pub [u32; 1]);
    impl<I: Identifier> Index<I> for Rows {
        type Output = u32;
        fn index(&self, id: I) -> &Self::Output { &self.0[id.index()] }
    }
    impl<I: Identifier> IndexMut<I> for Rows {
        fn index_mut(&mut self, mut id: I) -> &mut Self::Output { &mut self.0[id.index_mut()] }
    }
}

fn main() {
    let mut rows = codec::Rows([7]);
    let id = codec::Id(0);
    rows[id] = 42;
    assert_eq!(rows[id], 42);
}
