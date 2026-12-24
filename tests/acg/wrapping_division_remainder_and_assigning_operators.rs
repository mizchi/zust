// Wrapping's `/` and `%` (wrapping `MIN / -1`, as std's) and its assigning operators `/=`, `%=`, `&=`, `|=`, `<<=` and `>>=`
// (cexpr's `Int(a / b)` of `Wrapping<i64>`).
use std::num::Wrapping;
use std::ops::{DivAssign, RemAssign};

#[derive(Debug, Clone, PartialEq)]
enum EvalResult {
    Int(Wrapping<i64>),
    Float(f64),
    Invalid,
}

impl<'a> DivAssign<&'a EvalResult> for EvalResult {
    fn div_assign(&mut self, rhs: &'a EvalResult) {
        use self::EvalResult::*;
        *self = match (&*self, rhs) {
            (&Int(a), &Int(b)) => Int(a / b),
            (&Float(a), &Int(b)) => Float(a / (b.0 as f64)),
            _ => Invalid,
        };
    }
}
impl<'a> RemAssign<&'a EvalResult> for EvalResult {
    fn rem_assign(&mut self, rhs: &'a EvalResult) {
        use self::EvalResult::*;
        *self = match (&*self, rhs) {
            (&Int(a), &Int(b)) => Int(a % b),
            _ => Invalid,
        };
    }
}

fn main() {
    let mut x = EvalResult::Int(Wrapping(17));
    x /= &EvalResult::Int(Wrapping(5));
    println!("{:?}", x);
    let mut y = EvalResult::Int(Wrapping(-17));
    y %= &EvalResult::Int(Wrapping(5));
    println!("{:?}", y);
    let mut f = EvalResult::Float(9.0);
    f /= &EvalResult::Int(Wrapping(2));
    println!("{:?}", f);
    let m = Wrapping(i64::MIN) / Wrapping(-1);
    let r = Wrapping(i8::MIN) % Wrapping(-1);
    println!("{} {}", m, r);
    let mut w = Wrapping(200u8);
    w /= Wrapping(3);
    w %= Wrapping(7);
    println!("{}", w);
    let mut b = Wrapping(0b1100u16);
    b &= Wrapping(0b1010);
    b |= Wrapping(0b0001);
    println!("{}", b);
    let mut s = Wrapping(1u32);
    s <<= 35;
    println!("{}", s);
    s >>= 1;
    println!("{}", s);
}
