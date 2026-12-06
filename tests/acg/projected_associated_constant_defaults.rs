use std::cell::Cell;

trait Packed {
    type Previous: Packed;
    const WIDTH: usize;
    const SHIFT: usize = Self::Previous::SHIFT + Self::Previous::WIDTH;
}
struct Base;
impl Packed for Base {
    type Previous = Base;
    const WIDTH: usize = 2;
    const SHIFT: usize = 0;
}
struct Slot<T>(T);
impl<T> Packed for Slot<T> {
    type Previous = Base;
    const WIDTH: usize = std::mem::size_of::<T>();
}
struct Generation<T>(T);
impl<T> Packed for Generation<T> {
    type Previous = Slot<T>;
    const WIDTH: usize = 1;
}

trait Config: Sized {
    type Field: Packed;
}
trait Metrics: Config {
    fn shift() -> usize { Self::Field::SHIFT }
}
impl<T: Config> Metrics for T {}
struct Selected;
impl Config for Selected {
    type Field = Generation<u32>;
}
impl Selected {
    fn offset() -> usize { Self::shift() }
}

fn main() {
    let bytes = Cell::new([1u8, 2, 3]);
    let view: &Cell<[u8]> = &bytes;
    let ptr = view.as_ptr();
    unsafe { (*ptr)[1] = 9; }
    println!("{} {:?} {}", Selected::offset(), bytes.get(), Generation::<u64>::SHIFT);
}
