use std::path::Path;
fn main() {
    let a = Path::new("/tmp/a/./b/").components();
    let b = Path::new("/tmp//a/b").components();
    let c = Path::new("tmp/a").components();
    let d = Path::new("./x/..").components();
    println!("{:?}", a);
    println!("{:#?}", c);
    println!("{:?}", d);
    println!("{:?}", Path::new("/tmp/a").iter());
    let owned = std::path::PathBuf::from("a/b");
    println!("{:?}", owned.iter());
    println!("{} {} {}", a == b, a == c, a != c);
    println!("{:?} {:?} {:?}", Ord::cmp(&a, &c), Ord::cmp(&c, &a), PartialOrd::partial_cmp(&a, &b));
    let e = Path::new("a/b").components();
    let f = Path::new("a.b").components();
    println!("{:?} {:?}", Ord::cmp(&e, &f), Path::new("a").components() < Path::new("a/b").components());
    let mut v = vec![Path::new("b").components(), Path::new("/a").components(), Path::new("a/c").components(), Path::new("a").components()];
    v.sort();
    println!("{:?}", v.iter().map(|c| c.as_path()).collect::<Vec<_>>());
    ancestors();
}


fn ancestors() {
    let mut a = std::path::Path::new("/tmp/a").ancestors();
    println!("{:?}", a);
    a.next();
    a.next();
    a.next();
    println!("{:?}", a);
}
