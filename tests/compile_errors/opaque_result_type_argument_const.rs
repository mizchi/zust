const fn width<T>(_: fn() -> T) -> usize { std::mem::size_of::<T>() }
fn small() -> impl Sized { 1u16 }
const WIDTH: usize = width::<u16>(small);

fn main() {}
