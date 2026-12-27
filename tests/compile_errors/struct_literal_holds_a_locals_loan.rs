// A struct literal with a local that borrows (`Failed { x: c }`) carries that borrow into the value returned: E0597 in
// rustc, though the literal's own type names no lifetime but `'static`.
struct Failed {
    x: Option<&'static str>,
}
fn check<'a>(k: &'a str) -> Result<&'a str, Failed> {
    let s = String::from("a");
    let c = Some(s.as_str());
    let r = if k.len() > 1 { Err(Failed { x: c }) } else { Ok(k) };
    r
}
fn main() {
    println!("{}", check("a").is_err_and(|e| e.x.is_some()));
}
