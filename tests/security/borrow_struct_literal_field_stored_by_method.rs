//! A method that stores into a field of a struct literal: the field read back holds the stored loan (E0506).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct P<'a, 'b> {
    x: &'a u32,
    z: &'b mut u32,
}
impl<'a, 'b> P<'a, 'b> {
    fn set(&mut self, v: &'a u32) {
        self.x = v;
    }
}
fn main() {
    let a = 1;
    let mut b = 2;
    let mut c = 3;
    let mut p = P { x: &a, z: &mut c };
    p.set(&b);
    *p.z += 1;
    let r = p.x;
    b = 5; //~ ERROR E0506
    println!("{r} {c}");
}
