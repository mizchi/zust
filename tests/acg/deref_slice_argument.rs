#[derive(Clone)]
struct Sample<T>(Vec<T>);
impl<T> std::ops::Deref for Sample<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}
fn append<T: Copy>(a: &Sample<T>, b: &Sample<T>) {
    let mut c = Vec::with_capacity(a.len() + b.len());
    c.extend_from_slice(a);
    c.extend_from_slice(b);
    let original: Sample<T> = a.clone();
    assert_eq!(original.0.len(), a.len());
    println!("{}", c.len());
}
fn main() {
    append(&Sample(vec![4]), &Sample(vec![5, 6]));
}
