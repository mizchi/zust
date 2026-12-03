// `v.into_iter()` of a `v: &Vec<T>` bound by `let` and then adapted: std's `impl IntoIterator for &Vec<T>`, the slice's
// iterator (regex-automata's `Properties::union(&props)` with `let mut it = props.into_iter().peekable()`)
use std::borrow::Borrow;
struct P(u32);
fn union<I, Q>(props: I) -> u32
where
    I: IntoIterator<Item = Q>,
    Q: Borrow<P>,
{
    let mut it = props.into_iter().peekable();
    let mut s = if it.peek().is_none() { 0 } else { 100 };
    for x in it {
        s += x.borrow().0;
    }
    s
}
fn count(v: &Vec<P>) -> usize {
    let it = v.into_iter().peekable();
    it.count()
}
fn main() {
    let v = vec![P(1), P(2)];
    println!("{} {} {}", union(&v), union(v.iter()), count(&v));
}
