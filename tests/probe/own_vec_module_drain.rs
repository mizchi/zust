// The program's own `mod vec` with a `Drain` (#254 review of `vec::Drain`): its path `vec::Drain` is that struct, not
// std's `vec::Drain` (the prelude's IntoIter), from the crate root and from a module beside it
mod vec {
    pub struct Drain<'a, T> {
        pub items: &'a mut Vec<T>,
    }

    impl<'a, T> Iterator for Drain<'a, T> {
        type Item = T;
        fn next(&mut self) -> Option<T> {
            self.items.pop()
        }
    }
}

mod user {
    use crate::vec;

    pub struct Holder<'a> {
        pub d: vec::Drain<'a, u8>,
    }

    pub fn make(v: &mut Vec<u8>) -> Holder<'_> {
        Holder { d: vec::Drain { items: v } }
    }
}

struct Top<'a> {
    d: vec::Drain<'a, u8>,
}

fn main() {
    let mut v = vec![1u8, 2, 3];
    let h = user::make(&mut v);
    let got: Vec<u8> = h.d.collect();
    println!("{:?} {:?}", got, v);
    let mut w = vec![4u8, 5];
    let t = Top { d: vec::Drain { items: &mut w } };
    println!("{:?}", t.d.collect::<Vec<u8>>());
}
