//! A field stored through a reference to a struct literal holds that loan when read back (E0506).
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
    {
        let q = &mut p;
        q.x = &b;
    }
    let r = p.x;
    b = 5; //~ ERROR E0506
    println!("{r}");
}
