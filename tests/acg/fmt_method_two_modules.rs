// A call to fmt uses the trait imported by its module.
mod dbg {
    use std::fmt::{self, Debug};
    pub fn show(s: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        s.fmt(f)
    }
}

mod disp {
    use std::fmt::Display;
    pub fn text<T: Display>(t: T) -> String {
        format!("{t}")
    }
}

struct W;

impl std::fmt::Display for W {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        dbg::show("a", f)
    }
}

fn main() {
    println!("{} {}", W, disp::text(1));
}
