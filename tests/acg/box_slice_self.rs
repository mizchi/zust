trait Size {
    fn size(self: Box<Self>) -> usize;
}
impl Size for str {
    fn size(self: Box<Self>) -> usize {
        self.len()
    }
}
impl<T> Size for [T] {
    fn size(self: Box<Self>) -> usize {
        self.len()
    }
}
fn main() {
    let b: Box<[u8]> = vec![1u8, 2].into_boxed_slice();
    let s: Box<str> = "hi".into();
    println!("{} {}", b.size(), s.size());
    let s: Box<str> = "abc".into();
    println!("{}", Size::size(s));
}
