// A trait object's associated type is its binding: `<dyn Y<F = u8> as Y>::F` is u8, and the higher-ranked
// `dyn for<'x> X<'x, G = fn(&i32) -> &'x i32>` gives its G
trait Y {
    type F;
}

trait X<'a> {
    type G: FnOnce(&i32) -> &'a i32;
}

fn count<T: Y + ?Sized>() -> usize {
    None::<T::F>.map(|_| 1).unwrap_or(7)
}

fn hr<T: for<'r> X<'r> + ?Sized>() -> usize {
    None::<T::G>.map(|g| *g(&0) as usize).unwrap_or(8)
}

fn call<'a, T: X<'a, G = fn(&i32) -> &'a i32> + ?Sized>(g: <T as X<'a>>::G) -> i32 {
    *g(&41) + 1
}

fn main() {
    println!("{}", count::<dyn Y<F = u8>>());
    println!("{}", hr::<dyn for<'x> X<'x, G = fn(&i32) -> &'x i32>>());
    println!("{}", call::<dyn X<'static, G = fn(&i32) -> &'static i32>>(|_| &1));
}
