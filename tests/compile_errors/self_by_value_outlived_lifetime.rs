struct H<'a> { r: &'a u32 }
impl<'a> H<'a> { fn ext<'b>(self) -> H<'b> where 'a: 'b { self } }
fn main() {
    let mut x = 1;
    let h = H { r: &x }.ext();
    x += 1;
    println!("{} {}", h.r, x);
}
