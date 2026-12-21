struct Tick(u8);
impl Clone for Tick {
    fn clone(&self) -> Self {
        Self(self.0 + 1)
    }
}

fn main() {
    let mut ticks = std::iter::repeat(Tick(9));
    println!("{} {}", ticks.next().unwrap().0, ticks.next().unwrap().0);
    let x = 9u8;
    let mut i = std::iter::repeat(&x);
    let y: &u8 = i.next().unwrap();
    println!("{} {}", y, std::ptr::eq(y, &x));
}
