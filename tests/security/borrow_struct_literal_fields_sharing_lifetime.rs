//! Two fields of a struct literal with one lifetime: reading one keeps the other's loan too (E0506).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct P<'a, 'b> {
    x: &'a u32,
    y: &'a u32,
    z: &'b mut u32,
}
fn main() {
    let a = 1;
    let mut b = 2;
    let mut c = 3;
    let p = P { x: &a, y: &b, z: &mut c };
    let r = p.x;
    b = 5; //~ ERROR E0506
    println!("{r}");
}
