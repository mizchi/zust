use std::fmt;

struct List(u8);

impl fmt::Debug for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List")
            .field("head", if self.0 == 0 { &"none" } else { &self.0 })
            .field("tail", match self.0 { 0 => &false, _ => &self.0 })
            .finish()
    }
}

fn main() {
    println!("{:?} {:?}", List(0), List(7));
}
