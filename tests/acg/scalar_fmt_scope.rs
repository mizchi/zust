mod extension {
    pub trait Fragment {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
    }

    impl Fragment for bool {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("extension")
        }
    }
}

use std::fmt::Display;

struct Flag(bool);

impl Flag {
    fn value(&self) -> bool {
        self.0
    }
}

impl Display for Flag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value().fmt(f)
    }
}

fn main() {
    println!("{} {}", Flag(true), Flag(false));
}
