struct W<'a, T> { v: T, _r: &'a u8 }
impl<'a, T> W<'a, T> { fn take<'b>(self) -> W<'b, T> { W { v: self.v, _r: &0 } } }
fn main() {
    let mut x = 1;
    let w = W { v: &x, _r: &0 };
    let t = w.take();
    x += 1;
    println!("{} {}", t.v, x);
}
