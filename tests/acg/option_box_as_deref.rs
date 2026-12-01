// `o.as_deref()` / `o.as_deref_mut()` of an `Option<Box<T>>` (syn's punctuated.rs), beside an Option<String>'s and
// an Option<Box<str>>'s
struct P<T> {
    inner: Vec<T>,
    last: Option<Box<T>>,
}
impl<T> P<T> {
    fn get(&self, index: usize) -> Option<&T> {
        if let Some(v) = self.inner.get(index) {
            Some(v)
        } else if index == self.inner.len() {
            self.last.as_deref()
        } else {
            None
        }
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let n = self.inner.len();
        if let Some(v) = self.inner.get_mut(index) {
            Some(v)
        } else if index == n {
            self.last.as_deref_mut()
        } else {
            None
        }
    }
}
fn main() {
    let mut p = P { inner: vec![1u8, 2], last: Some(Box::new(3u8)) };
    if let Some(x) = p.get_mut(2) {
        *x += 10;
    }
    let s: Option<String> = Some("hi".to_string());
    let b: Option<Box<str>> = Some("bx".to_string().into_boxed_str());
    println!("{:?} {:?} {:?} {:?} {:?}", p.get(0), p.get(2), p.get(3), s.as_deref(), b.as_deref());
}
