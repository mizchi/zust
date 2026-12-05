use std::mem::ManuallyDrop;
#[derive(Clone, Copy)]
struct P<'a> { r: &'a u32 }
struct E<'a> { p: P<'a> }
fn main() {
    let mut x = 1;
    let b = Box::new(ManuallyDrop::new(E { p: P { r: &x } }));
    let c = b.p;
    drop(b);
    x += 1;
    println!("{}", c.r);
}
