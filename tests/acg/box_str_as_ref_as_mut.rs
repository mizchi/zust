// `as_ref` / `as_mut` of a Box: the place it owns, a `Box<str>`'s as `&str` / `&mut str`
fn main() {
    let mut b: Box<i32> = Box::new(1);
    *b.as_mut() += 1;
    println!("{}", b.as_ref());
    let mut s: Box<[u8]> = vec![1u8, 2].into_boxed_slice();
    s.as_mut()[0] = 9;
    println!("{:?}", s.as_ref());
    let mut t: Box<str> = "abc".into();
    let r: &str = t.as_ref();
    println!("{r}");
    t.as_mut().make_ascii_uppercase();
    println!("{t}");
    let m: &mut str = t.as_mut();
    m.make_ascii_lowercase();
    println!("{m}");
    println!("{}", t.len());
}
