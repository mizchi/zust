// The `&str` read out of a `&Vec<&str>` still borrows the String (rustc's E0502)
fn main() {
    let mut s = String::from("a");
    let v = vec![s.as_str()];
    let t = &v;
    let x = t[0];
    s.push('b');
    println!("{x}");
}
