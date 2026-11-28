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
// (and a trait's `reverse(self)` for `&[u8]`: the receiver as it is reaches it before the slice's `&mut self` one; a
// trait's `const TAG: f64` for f32 is an f64; a trait's by-value default `eq` is no `==`; `Vec::from(&array)` clones
// the items whatever `to_vec` a trait gives the array)
trait Read {
    fn reverse(self) -> usize;
}
impl Read for &[u8] {
    fn reverse(self) -> usize {
        self.len() + 100
    }
}
trait Tagged {
    const TAG: f64;
}
impl Tagged for f32 {
    const TAG: f64 = 1.0;
}
#[derive(PartialEq, Clone, Copy)]
struct Q;
trait Other {
    fn eq(self, _: &Self) -> bool
    where
        Self: Sized,
    {
        false
    }
}
impl Other for Q {}
trait ToV {
    fn to_vec(&self) -> Vec<i32>;
}
impl ToV for [i32; 2] {
    fn to_vec(&self) -> Vec<i32> {
        vec![99]
    }
}
fn main() {
    let v = vec![1u8, 2, 3];
    let s: &[u8] = &v;
    println!("{} {:?}", s.reverse(), v);
    let x = 1.0;
    let b = x == f32::TAG;
    let y: f64 = x;
    println!("{} {} {}", b, y, Q.eq(&Q));
    let w: Vec<i32> = Vec::from(&[1i32, 2]);
    println!("{:?} {:?}", w, [1i32, 2].to_vec());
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
