use std::ops::Deref;
trait View {
    type Pixel;
    fn get(&self) -> Self::Pixel;
}
struct Img(u8);
impl Img {
    fn get(&self) -> &u8 {
        &self.0
    }
}
impl View for Img {
    type Pixel = u8;
    fn get(&self) -> u8 {
        *self.get()
    }
}
struct Sub<I> {
    image: I,
}
impl<I> Sub<I> {
    fn sample(&self) -> <I::Target as View>::Pixel
    where
        I: Deref,
        I::Target: View,
    {
        let borrowed = &*self.image;
        let p = borrowed.get();
        p
    }
}
fn main() {
    let a = Img(3);
    println!("{}", Sub { image: &a }.sample());
}
