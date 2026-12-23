// `t.trim()` through a `&&str` still borrows the String the inner `&str` does (rustc's E0597)
fn main() {
    let x;
    {
        let s = String::from("a");
        let r: &str = &s;
        let t = &r;
        x = t.trim();
    }
    println!("{x}");
}
