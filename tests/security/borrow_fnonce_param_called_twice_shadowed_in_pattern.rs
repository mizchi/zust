//! A by-value FnOnce parameter called from two closures (E0382), where an earlier `if let` pattern binds the same
//! name: the pattern's binding is scoped to its block, so both closures still take the parameter.
//@ pattern: a parameter the body binds again (`let mut f = Some(f);`), which the closures do capture
//@ expect: reject
fn run(f: impl FnOnce() -> u8, o: Option<u8>) -> u8 {
    if let Some(f) = o {
        return f;
    }
    let c = || f();
    let d = || f(); //~ ERROR E0382
    c() + d()
}
fn main() {
    let s = String::from("a");
    println!("{}", run(move || s.len() as u8, None));
}
