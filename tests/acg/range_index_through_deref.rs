use std::ops::Deref;

#[derive(Clone, Copy)]
struct View<'a>(&'a [u8]);

impl<'a> Deref for View<'a> {
    type Target = &'a [u8];
    fn deref(&self) -> &Self::Target { &self.0 }
}

fn make(data: &[u8]) -> View<'_> { View(data) }

fn compare<T>(data: &[u8], _: T) -> bool {
    let suffix = make(data);
    let range = 0..2;
    data[0] == suffix[range.clone()][0] && *data == **suffix
}

fn main() {
    println!("{}", compare(&[3, 7], 0u8));
}
