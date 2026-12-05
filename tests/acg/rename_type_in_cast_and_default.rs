// A name renamed apart by module, in a type's place that reads like a value's: a parenthesized cast target,
// `x as (Word)`, and a bounded generic parameter's default, `<T: Sized = Token>`
mod m {
    pub type Word = u32;
    pub struct Token { pub n: u8 }
    pub struct Wrap<T: Sized = Token>(pub T);
    #[allow(unused_parens)]
    pub fn f(x: u32) -> u32 { x as (Word) }
}
mod n {
    pub struct Word { pub a: u8 }
    pub struct Token { pub n: u8 }
}
fn main() {
    let w: m::Wrap = m::Wrap(m::Token { n: 3 });
    println!("{} {} {} {}", m::f(5), w.0.n, n::Word { a: 1 }.a, n::Token { n: 2 }.n);
}
