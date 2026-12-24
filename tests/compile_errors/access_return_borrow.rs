struct Items<'a>(&'a mut String);
fn take<'a, T: Into<Items<'a>>>(value: T) -> &'a str {
    value.into().0.as_str()
}
fn main() {
    let mut s = String::from("x");
    let v = take(Items(&mut s));
    s.clear();
    println!("{}", v);
}
