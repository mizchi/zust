struct Left(u32);
struct Right(u32);
impl PartialEq<Right> for Left {
    fn eq(&self, rhs: &Right) -> bool {
        self.0 == rhs.0
    }
}
struct Entry<T> {
    key: T,
}
fn direct<A, B>(lhs: &A, rhs: &B) -> bool
where
    A: PartialEq<B>,
{
    *lhs == *rhs
}
fn apply<A, B, F>(lhs: &Entry<A>, rhs: &Entry<B>, f: F) -> bool
where
    F: FnOnce(&Entry<A>, &Entry<B>) -> bool,
{
    f(lhs, rhs)
}
fn via_closure<A, B>(lhs: &Entry<A>, rhs: &Entry<B>) -> bool
where
    A: PartialEq<B>,
{
    apply(lhs, rhs, |a, b| a.key == b.key)
}
fn main() {
    let lhs = Entry { key: Left(42) };
    let rhs = Entry { key: Right(42) };
    println!("{} {}", direct(&lhs.key, &rhs.key), via_closure(&lhs, &rhs));
}
