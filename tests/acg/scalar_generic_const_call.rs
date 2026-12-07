const fn id<T>(value: T) -> T { value }
const fn pick<T: Copy>(first: T, _: T) -> T { first }
const fn identity_bool<T>(value: T) -> T { let copy = value; copy }
struct Signed<const N: i16>;
impl<const N: i16> Signed<N> { fn get(self) -> i16 { N } }
struct Count<const N: usize>;
impl<const N: usize> Count<N> { fn get(self) -> usize { N } }
struct Choice<const FLAG: bool>;
impl<const FLAG: bool> Choice<FLAG> { fn get(self) -> bool { FLAG } }
fn main() {
    println!("{} {} {}", Signed::<{ id::<i16>(-9) }>.get(), Count::<{ pick(13, 3usize) }>.get(), Choice::<{ identity_bool(true) }>.get());
}
