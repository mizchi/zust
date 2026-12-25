trait Atom: Copy {}
impl Atom for i32 {}
#[derive(Clone, Copy)]
struct Set<T: Atom>(Option<T>);
impl<T: Atom> Default for Set<T> {
    fn default() -> Self {
        Self(None)
    }
}
impl<T: Atom> Extend<T> for Set<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for v in iter {
            self.0 = Some(v);
        }
    }
}
impl<T: Atom> Extend<Set<T>> for Set<T> {
    fn extend<I: IntoIterator<Item = Set<T>>>(&mut self, iter: I) {
        for v in iter {
            self.0 = v.0;
        }
    }
}
impl<T: Atom> FromIterator<Set<T>> for Set<T> {
    fn from_iter<I: IntoIterator<Item = Set<T>>>(iter: I) -> Self {
        let mut set = Set::default();
        set.extend(iter);
        set
    }
}
fn main() {
    let s: Set<i32> = [Set(Some(2)), Set(Some(4))].into_iter().collect();
    println!("{}", s.0.unwrap());
}
