// The value of an `if let` borrows what its binding owns, and is stored but not read (rustc's E0597)
fn main() {
    let v = Some(String::from("a"));
    let _a = if let Some(s) = v { s.trim() } else { "" };
}
