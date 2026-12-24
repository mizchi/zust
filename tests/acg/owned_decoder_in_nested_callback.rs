pub trait Decode<'a> {
    fn decode(&self) -> u8;
}

pub struct BitStringRef<'a>(&'a [u8]);

impl<'a> Decode<'a> for BitStringRef<'a> {
    fn decode(&self) -> u8 {
        self.0[0]
    }
}

fn call<T, F: FnOnce(T) -> u8>(t: T, f: F) -> u8 {
    let g = |t: T| f(t);
    g(t)
}

fn need<'a, T: Decode<'a>>(t: T) -> u8 {
    t.decode()
}

fn outer<'a, T: Decode<'a>>(t: T) -> u8 {
    call(t, |t| need(t))
}

fn main() {
    println!("{}", outer(BitStringRef(&[7])));
}
