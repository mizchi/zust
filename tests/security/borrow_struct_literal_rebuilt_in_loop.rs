//! A struct literal rebuilt in a loop from a field of the old one holds the loans of both iterations (E0506).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct P<'a, 'b> {
    x: &'a u32,
    z: &'b mut u32,
}
fn main() {
    let a = 1;
    let mut b = 2;
    let mut c = 3;
    let mut p = P { x: &a, z: &mut c };
    let mut r = p.x;
    for i in 0..2 {
        if i == 1 {
            b = 5; //~ ERROR E0506
        }
        println!("{r}");
        p = P { x: &b, z: p.z };
        r = p.x;
    }
}
