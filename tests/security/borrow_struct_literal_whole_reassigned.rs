//! A struct literal assigned over another holds the new literal's loans, though a field is read from the old (E0506).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
#[derive(Clone, Copy)]
struct P<'a, 'b> {
    x: &'a u32,
    y: &'b u32,
}
fn main() {
    let a = 1;
    let mut b = 2;
    let c = 3;
    let s = &b;
    let mut p = P { x: &a, y: s };
    println!("{}", p.y);
    p = P { x: s, y: &c };
    let r = p.x;
    b = 5; //~ ERROR E0506
    println!("{r}");
}
