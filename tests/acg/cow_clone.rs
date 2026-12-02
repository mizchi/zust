// `Cow::clone` keeps the variant: a borrowed text or slice stays borrowed, an owned one is copied.
use std::borrow::Cow;

fn main() {
    let a: Cow<str> = Cow::Borrowed("hi");
    let b: Cow<str> = Cow::Owned(String::from("yo"));
    let (c, d) = (a.clone(), b.clone());
    println!("{} {} {} {}", a, b, c, d);
    println!("{}", matches!(c, Cow::Borrowed(_)) && matches!(d, Cow::Owned(_)));
    let v = vec![1u8, 2, 3];
    let f: Cow<[u8]> = Cow::Borrowed(&v[..]);
    let g: Cow<[u8]> = Cow::Owned(vec![4u8]);
    let (h, i) = (f.clone(), g.clone());
    println!("{} {} {}", h.len(), i.len(), matches!(h, Cow::Borrowed(_)) && matches!(i, Cow::Owned(_)));
}
