use std::ops::{Deref, DerefMut};
#[derive(Clone)]
struct Text(String);
impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.as_str()
    }
}
impl DerefMut for Text {
    fn deref_mut(&mut self) -> &mut str {
        self.0.as_mut_str()
    }
}
impl Text {
    fn lower(&self) -> Self {
        let mut t = self.clone();
        t.make_ascii_lowercase();
        t
    }
}
fn main() {
    let a = Text(String::from("ABC"));
    println!("{} {}", a.0, a.lower().0);
}
