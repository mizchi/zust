// An unused local of a const fn whose initializer has a panic it does not reach (by `||`, `&&` or an `if`): the
// constant is the fn's value, as rustc evaluates it
struct S { x: u8 }
const fn make() -> S {
    let _either = true || panic!("boom");
    let _both = false && panic!("boom");
    let _branch = if true { 1u8 } else { panic!("boom") };
    S { x: 7 }
}
static VALUE: S = make();
fn main() { println!("{}", VALUE.x); }
