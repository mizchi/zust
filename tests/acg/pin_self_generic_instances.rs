use std::pin::Pin;
struct C<T>(T);
trait AW { fn fl(self: Pin<&mut Self>) -> u8; fn sh(self: Pin<&mut Self>) -> u8; }
impl AW for C<u8> { fn fl(self: Pin<&mut Self>) -> u8 { 1 } fn sh(self: Pin<&mut Self>) -> u8 { self.fl() } }
impl AW for C<u16> { fn fl(self: Pin<&mut Self>) -> u8 { 2 } fn sh(self: Pin<&mut Self>) -> u8 { self.fl() } }
trait BW { fn fl(&mut self) -> u8; fn sh(&mut self) -> u8; }
impl BW for C<i8> { fn fl(&mut self) -> u8 { 3 } fn sh(&mut self) -> u8 { self.fl() } }
impl BW for C<i16> { fn fl(&mut self) -> u8 { 4 } fn sh(&mut self) -> u8 { self.fl() } }
fn main() {
    let mut c = C(1u8); let mut d = C(1u16);
    println!("{} {}", Pin::new(&mut c).sh(), Pin::new(&mut d).sh());
    let mut e = C(1i8); let mut f = C(1i16);
    println!("{} {}", e.sh(), f.sh());
}
