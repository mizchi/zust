#[derive(Copy, Clone)]
struct Wrap<F: Copy>(F);

impl<F: Copy + FnOnce()> Wrap<F> {
    const fn make(self) -> fn() { invoke::<F> }
}

fn invoke<T: FnOnce()>() {
    assert_eq!(std::mem::size_of::<T>(), 0);
    unsafe { std::mem::transmute_copy::<(), T>(&())() }
}
fn left() { println!("left"); }
fn right() { println!("right"); }

static A: fn() = Wrap(left).make();
static B: fn() = Wrap(right).make();

fn main() {
    A();
    B();
    A();
}
