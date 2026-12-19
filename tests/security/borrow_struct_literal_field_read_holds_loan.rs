//! A field of a struct literal read into a local holds the loan the literal took for that field (E0506).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct P<'a, 'b> {
    x: &'a u32,
    z: &'b u32,
}
fn main() {
    let a = 1;
    let mut b = 2;
    let p = P { x: &a, z: &b };
    let r = p.z;
    b = 5; //~ ERROR E0506
    println!("{r} {}", p.x);
}
