struct S { x: u8 }
const fn make() -> S {
    let _unused = false || panic!("boom");
    S { x: 7 }
}
static VALUE: S = make();
fn main() { println!("{}", VALUE.x); }
