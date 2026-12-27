use std::collections::BTreeMap;

// a program's trait with a blanket `borrow` method (rand's SampleBorrow, imported by proptest) does not take over
// std's `Borrow::borrow` that a map keyed by `&str` looks its keys up through
mod uniform {
    pub trait SampleUniform {}
    impl SampleUniform for u8 {}
    impl SampleUniform for i32 {}
    pub trait SampleBorrow<Borrowed> {
        fn borrow(&self) -> &Borrowed;
    }
    impl<Borrowed> SampleBorrow<Borrowed> for Borrowed where Borrowed: SampleUniform {
        fn borrow(&self) -> &Borrowed {
            self
        }
    }
    impl<Borrowed> SampleBorrow<Borrowed> for &Borrowed where Borrowed: SampleUniform {
        fn borrow(&self) -> &Borrowed {
            self
        }
    }
}

mod user {
    use crate::uniform::{SampleBorrow, SampleUniform};
    pub fn low<X: SampleUniform + Copy, B: SampleBorrow<X>>(b: B) -> X {
        *b.borrow()
    }
}

fn main() {
    let mut m: BTreeMap<&str, i32> = BTreeMap::new();
    m.insert("b", 2);
    m.insert("a", 1);
    m.insert("c", 3);
    let k: &str = "a";
    println!("{:?} {:?} {}", m.get(k), m.get("zz"), m.contains_key("b"));
    if let Some(v) = m.get_mut("c") {
        *v += 10;
    }
    println!("{:?} {:?}", m.remove("b"), m);
    println!("{} {}", user::low::<u8, _>(&7u8), user::low::<i32, _>(-4));
}
