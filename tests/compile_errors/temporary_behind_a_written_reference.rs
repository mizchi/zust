struct Image {
    n: u8,
}
fn image(n: u8) -> Image {
    Image { n }
}
impl Image {
    fn get(&self) -> &u8 {
        &self.n
    }
}
fn main() {
    let o = (&image(3)).get();
    println!("{}", o);
}
