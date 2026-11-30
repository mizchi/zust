// `Box::new` / `Box::as_ref` / `Box::as_mut` as values (syn's `.map(Box::new)`), and `option::IntoIter<T>` as a type:
// what Option's `into_iter()` gives
use std::option;
struct Last<'a> {
    last: option::IntoIter<&'a u8>,
}
fn main() {
    let a: Option<Box<u8>> = Some(3u8).map(Box::new);
    let r: Option<&u8> = a.as_ref().map(Box::as_ref);
    let mut b = Some(Box::new(5u8));
    if let Some(m) = b.as_mut().map(Box::as_mut) {
        *m += 1;
    }
    let l = Last { last: r.into_iter() };
    let n: u32 = l.last.map(|x| *x as u32).sum();
    println!("{:?} {:?} {}", a, b, n);
}
