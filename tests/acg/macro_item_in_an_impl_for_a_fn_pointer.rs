// A macro call that expands to items in the body of an impl for a fn pointer type (`noshrink!();` in proptest's
// `impl<T: fmt::Debug> ValueTree for fn() -> T`): an impl item, not a statement of a fn body
use std::fmt;

macro_rules! noshrink {
    () => {
        fn simplify(&self) -> bool {
            false
        }
        fn complicate(&self) -> bool {
            false
        }
    };
}

trait ValueTree {
    type Value: fmt::Debug;
    fn current(&self) -> Self::Value;
    fn simplify(&self) -> bool;
    fn complicate(&self) -> bool;
}

impl<T: fmt::Debug> ValueTree for fn() -> T {
    type Value = T;
    noshrink!();
    fn current(&self) -> T {
        self()
    }
}

impl ValueTree for fn(u8) -> u8 {
    type Value = u8;
    noshrink!();
    fn current(&self) -> u8 {
        self(4)
    }
}

fn seven() -> u8 {
    7
}

fn double(x: u8) -> u8 {
    x * 2
}

fn main() {
    let f: fn() -> u8 = seven;
    let g: fn(u8) -> u8 = double;
    println!("{:?} {} {}", f.current(), f.simplify(), f.complicate());
    println!("{:?} {}", g.current(), g.simplify());
}
