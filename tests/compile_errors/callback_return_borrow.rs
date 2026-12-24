fn budget<R>(f: impl FnOnce() -> R) -> R { f() }
fn bad() -> &'static str {
    let s = String::from("cx");
    budget(|| s.as_str())
}
fn main() { println!("{}", bad()); }
