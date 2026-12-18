// A const path in a pattern gives the scrutinee the const's type (a literal is not left to fall back to i32), and the
// elements of a slice pattern take the array's element type from a later use
#![allow(deprecated)]
use std::mem::size_of_val;
struct D;
impl D {
    const C: u8 = 3;
    const W: usize = 1;
    fn g(&self) -> usize { let n = 3; match n { Self::C => size_of_val(&n), _ => 0 } }
}
trait T { const C: i16; const E: u8 = 6; fn g() -> usize; }
struct S;
impl T for S { const C: i16 = -1; fn g() -> usize { let n = -1; match n { Self::C => size_of_val(&n), _ => 0 } } }
mod m { pub struct D; impl D { pub const C: u64 = 3; } }
struct W<X>(X);
impl W<u8> { const C: u16 = 1; }
fn main() {
    let n = 3;
    match n { D::C => println!("D::C {}", size_of_val(&n)), _ => println!("other") }
    let n = 1;
    if let D::W = n { println!("D::W {}", size_of_val(&n)); }
    println!("Self::C {} {}", D.g(), S::g());
    let n = 6;
    match n { S::E => println!("S::E {}", size_of_val(&n)), _ => {} }
    let n = 3;
    match n { m::D::C => println!("m::D::C {}", size_of_val(&n)), _ => {} }
    let n = 1;
    match n { W::<u8>::C => println!("W::<u8>::C {}", size_of_val(&n)), _ => {} }
    let n = 65535;
    match n { std::u16::MAX => println!("std::u16::MAX {}", size_of_val(&n)), _ => {} }
    let n = 255;
    match n { u8::MAX => println!("u8::MAX {}", size_of_val(&n)), _ => {} }
    let n = 1;
    match n { u64::BITS => {} _ => println!("u64::BITS {}", size_of_val(&n)) }
    let x = 1.0;
    match x { f32::MAX => println!("max"), _ => println!("f32::MAX {}", size_of_val(&x)) }
    let c = 'a';
    match c { char::MAX => println!("max"), _ => println!("char::MAX other") }
    let r = &[1, 2];
    if let [x, _] = r { let _: &u64 = x; println!("slice {}", size_of_val(r)); }
    let v = [1, 2, 3];
    if let [first, rest @ ..] = &v { let _: &[u16] = rest; println!("rest {} {}", first, size_of_val(&v)); }
}
