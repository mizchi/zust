use std::error::Error as StdError;
use std::fmt::{self, Debug, Display};

mod ser {
    pub trait Error: Sized + std::error::Error {
        fn custom<T: std::fmt::Display>(msg: T) -> Self;
    }
}

impl ser::Error for fmt::Error {
    fn custom<T: Display>(_msg: T) -> Self { fmt::Error }
}

struct Detail(u8);
impl Debug for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "debug {}", self.0) }
}
impl Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "detail {}", self.0) }
}
impl StdError for Detail {}

fn show(e: &dyn StdError) {
    println!("{} | {:?} | {} | {}", e, e, e.to_string(), e.source().is_none());
}

fn main() {
    show(&<fmt::Error as ser::Error>::custom("x"));
    show(&Detail(7));
}
