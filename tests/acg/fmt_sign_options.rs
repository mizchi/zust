use std::fmt::{self, Display, Formatter};

struct Flags;

impl Display for Flags {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", f.sign_plus(), f.sign_minus(), f.sign_aware_zero_pad())
    }
}

fn main() {
    println!("[{}] [{:+}] [{:-}] [{:04}]", Flags, Flags, Flags, Flags);
    println!("[{:-04}] [{:+04}] [{:->4}] [{:0>4}]", Flags, Flags, Flags, Flags);
}
