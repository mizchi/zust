// Methods on associated consts named by a path with type arguments or a qualified self, and on a number-typed
// associated const of a plain path (#662, zlib-rs)
struct S<const N: usize>;
impl<const N: usize> S<N> {
    const ZEROS: [u8; N] = [0; N];
}
trait T {
    const Z: [u8; 4];
}
struct U;
impl T for U {
    const Z: [u8; 4] = [1, 2, 3, 4];
}
struct State;
impl State {
    const BIT_BUF_SIZE: u8 = 64;
    const SHIFT: i16 = -3;
}
fn main() {
    println!("{}", S::<4>::ZEROS.len());
    println!("{}", S::<3>::ZEROS.iter().count());
    println!("{:?}", <U as T>::Z.first());
    println!("{:?}", <U as T>::Z.iter().rev().collect::<Vec<_>>());
    let it = S::<2>::ZEROS.iter();
    println!("{}", it.count());
    println!("{}", State::BIT_BUF_SIZE.div_ceil(7) as usize);
    println!("{}", State::SHIFT.abs());
}
