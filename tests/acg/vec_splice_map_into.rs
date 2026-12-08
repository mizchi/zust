fn main() {
    let mut v: Vec<String> = vec!["x".to_string()];
    v.extend(["p"].into_iter().map(Into::into));
    let mut w: Vec<String> = vec![];
    w.splice(0..0, ["q"].into_iter().map(Into::into));
    let mut u: Vec<String> = vec![];
    u.splice(0..0, ["r"].into_iter().map(|s| s.into()));
    println!("{:?} {:?} {:?}", v, w, u);
}
