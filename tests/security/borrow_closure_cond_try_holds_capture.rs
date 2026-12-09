//! A closure whose `if` condition has a `?` may give out an error made of its capture: its result holds the capture's loan.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn check(s: &String) -> Result<usize, &str> {
    if s.is_empty() { Err(s.as_str()) } else { Ok(s.len()) }
}

fn main() {
    let mut s = String::new();
    let f = || -> Result<i32, &str> { if check(&s)? > 1 { Ok(1) } else { Ok(0) } };
    let r = f();
    s.push('a'); //~ ERROR E0502
    println!("{:?} {}", r, s);
}
