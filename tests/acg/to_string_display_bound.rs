use std::fmt::{self, Display};

struct Name(u32);

impl Display for Name {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "name{}", self.0)
    }
}

fn render(value: &impl ToString) -> String {
    value.to_string()
}

fn main() {
    println!("{}", render(&Name(42)));
}
