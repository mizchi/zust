struct S { x: u8 }
const fn make() -> S {
    let _unused: [(); 1] = [panic!("boom")];
    S { x: 7 }
}
static VALUE: S = make();
fn main() { println!("{}", VALUE.x); }
