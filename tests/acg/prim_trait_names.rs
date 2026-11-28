// Methods of the program's traits whose names std's primitives have built in, and receivers the built-in paths took
// for themselves (CodeRabbit on #224):
// - a `bool`'s `saturating_mul`, a trait's: the integer fast path is no bool's;
// - `s[1..].first_mut()` with a trait's `&self` `first_mut` for `[u8]`: the shared autoref reaches it before the
//   slice's `&mut self` one;
// - `().ping()` where the one impl for `()` has a where clause;
// - `&x as *const dyn Mark`: the cast does not make `x` the trait object's type, a later `u8` does;
// - a char literal `'('` before a named width argument: no delimiter, `w = width` is still the usize.
trait Sat {
    fn saturating_mul(&self, rhs: u16) -> u16;
}
impl Sat for bool {
    fn saturating_mul(&self, rhs: u16) -> u16 {
        if *self { rhs * 100 } else { 0 }
    }
}
trait Shared {
    fn first_mut(&self) -> usize;
}
impl Shared for [u8] {
    fn first_mut(&self) -> usize {
        100 + self.len()
    }
}
trait Ping {
    fn ping(&self) -> u8;
}
impl Ping for () where (): Copy {
    fn ping(&self) -> u8 {
        1
    }
}
trait Mark {
    fn m(&self) -> u32;
}
impl Mark for u8 {
    fn m(&self) -> u32 {
        8
    }
}
fn main() {
    let r = true.saturating_mul(3);
    let z: u16 = r;
    println!("{} {}", z, false.saturating_mul(3));
    let a = [1u8, 2, 3];
    let s: &[u8] = &a;
    println!("{}", s[1..].first_mut());
    let mut b = [1u8, 2, 3];
    if let Some(f) = b[1..].iter_mut().next() {
        *f = 9;
    }
    println!("{:?}", b);
    println!("{}", ().ping());
    let x = 1;
    let p = &x as *const dyn Mark;
    let y: u8 = x;
    println!("{} {} {}", y, unsafe { (*p).m() }, std::mem::size_of_val(&x));
    let width = 5;
    println!("[{:w$}]|", '(', w = width);
    println!("{}", std::mem::size_of_val(&width));
}
