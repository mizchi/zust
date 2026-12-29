// A glob import of one of the program's modules brings the traits that module has, not every trait of the program:
// `r.saturating_add(1)` of `r: &usize` beside an `impl SaturatingAdd for usize` taking `&self` is usize's own method
// where no module the glob reaches has the trait (proptest's collection.rs, `use crate::strategy::*`), and the trait's
// where one does
mod num {
    pub trait SaturatingAdd: Sized {
        fn saturating_add(&self, v: &Self) -> Self;
    }
    impl SaturatingAdd for usize {
        fn saturating_add(&self, v: &Self) -> Self {
            usize::saturating_add(*self, *v) + 100
        }
    }
}
mod other {
    pub fn helper() -> usize {
        7
    }
    pub mod inner {
        pub fn twice(x: usize) -> usize {
            x * 2
        }
    }
    pub use self::inner::*;
}
mod reexport {
    pub use crate::num::SaturatingAdd;
}
mod chain {
    pub use crate::reexport::*;
}
mod user {
    use crate::other::*;
    pub fn bump(r: &usize) -> usize {
        r.saturating_add(1)
    }
    pub fn end(r: core::ops::RangeInclusive<usize>) -> usize {
        twice(r.end().saturating_add(1)) + helper()
    }
}
mod user2 {
    use crate::chain::*;
    pub fn bump(r: &usize) -> usize {
        r.saturating_add(&1)
    }
}
fn main() {
    let x = 5usize;
    println!("{} {} {}", user::bump(&x), user::end(2..=9), user2::bump(&x));
}
