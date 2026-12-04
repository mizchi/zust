// a blanket impl whose bounds a `&mut str` does not meet: the probe goes on to `impl Zeroize for str` (zeroize)
trait DefaultIsZeroes: Copy + Default + Sized {}
trait Zeroize {
    fn zeroize(&mut self);
}
impl<Z: DefaultIsZeroes> Zeroize for Z {
    fn zeroize(&mut self) {
        *self = Z::default();
    }
}
impl DefaultIsZeroes for u8 {}
impl Zeroize for str {
    fn zeroize(&mut self) {
        unsafe {
            for b in self.as_bytes_mut() {
                *b = 0;
            }
        }
    }
}
fn main() {
    let mut b: Box<str> = "abc".into();
    b.as_mut().zeroize();
    println!("{:?}", b.as_bytes());
    let mut s = String::from("xy");
    s.as_mut_str().zeroize();
    println!("{:?}", s.as_bytes());
    let m: &mut str = s.as_mut_str();
    m.zeroize();
    let mut x = 7u8;
    x.zeroize();
    (&mut x).zeroize();
    println!("{x}");
}
