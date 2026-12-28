// `use Option::{self as State, None as Ended, Some as Going};` (itertools' multi_product) beside another module's
// `struct Option` (prost-types').
mod types {
    #[derive(Debug, Default)]
    pub struct Option {
        pub name: String,
    }
}

mod product {
    use Option::{self as State, None as Ended, Some as Going};

    pub fn step(n: u32) -> State<u32> {
        if n == 0 { Ended } else { Going(n - 1) }
    }

    pub fn run(mut n: u32) -> u32 {
        let mut k = 0;
        while let Going(m) = step(n) {
            n = m;
            k += 2;
        }
        k
    }
}

mod own {
    #[derive(Debug, Clone, Copy)]
    pub enum Result {
        Good,
        Bad,
    }

    use self::Result::{self as Outcome, Bad as No, Good as Yes};

    pub fn of(b: bool) -> Outcome {
        if b { Yes } else { No }
    }
}

fn main() {
    println!("{:?} {:?} {}", product::step(0), product::step(3), product::run(4));
    println!(
        "{:?} {:?} {:?}",
        types::Option::default(),
        own::of(true),
        own::of(false)
    );
}
