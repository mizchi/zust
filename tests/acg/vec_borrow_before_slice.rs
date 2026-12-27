use std::ops::Deref;
trait Mark {}
impl Mark for u16 {}
trait Remove {
    fn remove_all(self) -> usize;
}
impl<T: Mark> Remove for &mut Vec<T> {
    fn remove_all(self) -> usize {
        let n = self.len();
        self.clear();
        n
    }
}
trait Slice {
    fn remove_all(&self) -> usize;
}
impl<T> Slice for [T] {
    fn remove_all(&self) -> usize {
        self.len() + 10
    }
}
struct Bucket<T> {
    values: Vec<T>,
}
impl<T: Mark> Bucket<T> {
    fn run(&mut self) -> usize {
        self.values.remove_all()
    }
}
fn main() {
    let mut store = Bucket {
        values: vec![1u16, 2, 3],
    };
    let n = store.run();
    let other = vec![1u32, 2];
    println!("{} {} {}", n, store.values.len(), other.remove_all());
    let _: &[u32] = other.deref();
}
