fn scalars() {
    let mut n = 5u32;
    n.clone_from(&7);
    println!("{}", n);
    let mut m = 5u64;
    let k = 8u64;
    m.clone_from(&k);
    println!("{}", m);
    let mut c = 'a';
    c.clone_from(&'b');
    let mut t = (1u8, 2u8);
    t.clone_from(&(3, 4));
    let mut a = [1u8, 2];
    a.clone_from(&[5, 6]);
    println!("{} {:?} {:?}", c, t, a);
}
fn main() {
    scalars();
    let mut n = 5u32;
    n.clone_from(&7);
    let mut s = String::from("a");
    s.clone_from(&String::from("yy"));
    let mut v = vec![1u8];
    let w = vec![2u8, 3];
    v.clone_from(&w);
    let mut o = Some(String::from("o"));
    o.clone_from(&None);
    let mut t = (1u8, String::from("t"));
    t.clone_from(&(2, String::from("u")));
    let r = &mut n;
    r.clone_from(&9);
    println!("{} {} {:?} {:?} {:?}", n, s, v, o, t);
    n.clone_from(&n.saturating_add(1));
    s.clone_from(&s.clone());
    println!("{} {}", n, s);
    let one = 1u32;
    let two = 2u32;
    let mut a = &one;
    a.clone_from(&&two);
    println!("{} {}", *a, one);
}
