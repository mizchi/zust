// std gaps syn hits: a slice's starts_with / ends_with (through a Vec), `str::get` of a range, `String::split_off`,
// `String::from(Box<str>)`, and `ptr::eq` of raw pointers (and of references coerced to them)
use std::ptr;
struct Entry(u8);
fn main() {
    let d: Vec<u8> = vec![1, 0, 0];
    let a = d.ends_with(&[0, 0]);
    let b = d.ends_with(&[1]);
    let s = "0x1f";
    let t = s.get(2..);
    let u = s.get(..1);
    let mut st = String::from("hello world");
    let rest = st.split_off(5);
    let bx: Box<str> = String::from("boxed").into_boxed_str();
    let sb = String::from(bx);
    let es = [Entry(1), Entry(2)];
    let p: *const Entry = &es[0];
    let q: *const Entry = &es[1];
    println!("{} {} {:?} {:?} {:?} {:?} {} {} {} {}", a, b, t, u, st, rest, sb, ptr::eq(p, q), ptr::eq(p, &es[0]), es[0].0 + es[1].0);
}
