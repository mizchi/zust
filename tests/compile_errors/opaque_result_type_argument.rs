fn width<T>(_: fn() -> T) -> usize { std::mem::size_of::<T>() }
fn small() -> impl Sized { 1u16 }

fn main() {
    println!("{}", width::<u16>(small));
}
