use std::fmt::{self, Debug, Display, Formatter};

#[derive(Debug)]
struct Label(u32);

struct AsDebug(Label);

impl Display for AsDebug {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let write: fn(&Label, &mut Formatter<'_>) -> fmt::Result = <Label as Debug>::fmt;
        write(&self.0, f)
    }
}

fn main() {
    println!("{}", AsDebug(Label(27)));
}
