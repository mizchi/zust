use std::ops::{Deref, DerefMut};
struct Wrapper(Vec<u32>);
impl Deref for Wrapper {
    type Target = Vec<u32>;
    fn deref(&self) -> &Vec<u32> { &self.0 }
}
impl DerefMut for Wrapper {
    fn deref_mut(&mut self) -> &mut Vec<u32> { &mut self.0 }
}
fn main() {
    let mut w = Wrapper(vec![0]);
    (*w).push(w.len() as u32);
}
