use std::borrow::ToOwned;

trait Convert: ToOwned {
    fn converted(&self) -> Self::Owned;
}

impl Convert for str {
    fn converted(&self) -> Self::Owned {
        self.to_owned()
    }
}

fn qualified(s: &str) -> <str as ToOwned>::Owned {
    s.to_owned()
}

fn main() {
    println!("{} {}", "from Self".converted(), qualified("from str"));
}
