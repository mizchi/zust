// (#474 review) `u8::from(300u16)` beside a program trait's `from` for u8 that is not in scope: std's From, which has no
// narrowing impl (E0277), not a cast
mod cast {
    pub trait NumCast: Sized { fn from<T: Copy>(n: T) -> Option<Self>; }
    impl NumCast for u8 { fn from<T: Copy>(_n: T) -> Option<Self> { None } }
}
fn main() {
    let x = u8::from(300u16);
    println!("{}", x);
}
