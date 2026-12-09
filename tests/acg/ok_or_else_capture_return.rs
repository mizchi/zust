// `?` / match on `Some(*e).ok_or_else(|| e.to_string())` with `e = &c[0]` of a local Vec: the closure's output
// (a String, a usize) holds no borrow, so the Ok payload returned does not hold the capture's loan of `c` (cc's
// target/parser.rs)
fn p1<'a>(t: &'a str) -> Result<&'a str, String> {
    let c: Vec<&'a str> = t.split('-').collect();
    let r = match &*c { [e] => Some(*e).ok_or_else(|| e.to_string())?, _ => "" };
    Ok(r)
}
fn p2<'a>(t: &'a str) -> Result<&'a str, String> {
    let c: Vec<&'a str> = t.split('-').collect();
    let r = match &*c { [e] => Some(*e).ok_or_else(|| String::new())?, _ => "" };
    Ok(r)
}
fn p3<'a>(t: &'a str) -> Result<&'a str, usize> {
    let c: Vec<&'a str> = t.split('-').collect();
    let r = match &*c { [e] => Some(*e).ok_or_else(|| e.len())?, _ => "" };
    Ok(r)
}
fn p4<'a>(t: &'a str) -> Result<&'a str, String> {
    let c: Vec<&'a str> = t.split('-').collect();
    let e = &c[0];
    let r = Some(*e).ok_or_else(|| e.to_string())?;
    Ok(r)
}
fn p5<'a>(t: &'a str) -> Result<&'a str, String> {
    let c: Vec<&'a str> = t.split('-').collect();
    let e = &c[0];
    let r = match Some(*e).ok_or_else(|| e.to_string()) { Ok(v) => v, Err(x) => return Err(x) };
    Ok(r)
}
fn main() { println!("{:?} {:?} {:?} {:?} {:?}", p1("x"), p2("y"), p3("z"), p4("w"), p5("v")); }
