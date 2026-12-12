use std::pin::Pin;

struct S;

impl S {
    unsafe fn m(self) -> u8 { 1 }
}

trait T {
    unsafe fn m(self: Pin<&mut Self>) -> u8;
}

impl T for S {
    unsafe fn m(self: Pin<&mut Self>) -> u8 { 2 }
}

fn main() {
    let mut s = S;
    let v = Pin::new(&mut s).m();
    println!("{}", v);
}
