trait Tokens {
    fn write(&self, out: &mut u32);
}
impl<T: ?Sized + Tokens> Tokens for &T {
    fn write(&self, out: &mut u32) {
        (**self).write(out);
    }
}
impl Tokens for usize {
    fn write(&self, out: &mut u32) {
        *out += *self as u32 + 100;
    }
}
impl Tokens for u32 {
    fn write(&self, out: &mut u32) {
        *out += *self;
    }
}
impl Tokens for bool {
    fn write(&self, out: &mut u32) {
        *out += if *self { 10 } else { 20 };
    }
}
struct Encoder<const WIDTH: u32, const FLAG: bool>;
impl<const WIDTH: u32, const FLAG: bool> Encoder<WIDTH, FLAG> {
    fn encode(&self) -> u32 {
        let mut out = 0;
        Tokens::write(&WIDTH, &mut out);
        let add = (WIDTH != 1).then(|| 2);
        Tokens::write(&WIDTH, &mut out);
        Tokens::write(&FLAG, &mut out);
        out + add.unwrap_or_default()
    }
}
fn main() {
    println!(
        "{} {}",
        Encoder::<4, true>.encode(),
        Encoder::<1, false>.encode()
    );
}
