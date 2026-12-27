// A `use` of std's item by its name shadows what a glob brings under that name, an item of the program's too:
// proptest's `use core::iter::Fuse;` beside `use crate::strategy::*;`, which brings its own `Fuse` struct
mod strategy {
    pub mod fuse {
        #[derive(Debug)]
        pub struct Fuse<T> {
            pub inner: T,
        }
    }
    pub use self::fuse::Fuse;

    pub fn wrap<T>(inner: T) -> Fuse<T> {
        Fuse { inner }
    }
}

mod user {
    use core::iter::Fuse;
    use core::iter::*;
    use crate::strategy::*;

    pub fn make() -> Fuse<std::vec::IntoIter<u8>> {
        let f: fn(std::vec::IntoIter<u8>) -> Fuse<std::vec::IntoIter<u8>> = Iterator::fuse;
        f(vec![1u8, 2].into_iter())
    }

    pub trait Named {
        fn name() -> &'static str;
    }

    impl<I> Named for Fuse<I> {
        fn name() -> &'static str {
            "std"
        }
    }

    pub fn own() -> crate::strategy::Fuse<u8> {
        wrap(3)
    }
}

mod plain {
    use crate::strategy::*;

    // (without the import, the glob's)
    pub fn own() -> Fuse<&'static str> {
        Fuse { inner: "glob" }
    }
}

fn main() {
    use user::Named;
    let v: Vec<u8> = user::make().collect();
    println!("{:?} {:?} {:?}", v, user::own(), plain::own());
    println!("{}", <std::iter::Fuse<std::vec::IntoIter<u8>> as Named>::name());
}
