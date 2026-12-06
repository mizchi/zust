use std::fmt::{self, Display, Formatter};

struct Diagnostic;

impl Display for Diagnostic {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("message")
    }
}

impl fmt::Debug for Diagnostic {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        <Diagnostic as std::fmt::Display>::fmt(self, f)
    }
}

fn main() {
    println!("{:?}", Diagnostic);
}
