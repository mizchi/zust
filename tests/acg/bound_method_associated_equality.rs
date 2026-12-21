trait View {
    type Pixel;
    fn first(&self) -> Self::Pixel;
    fn pixels(&self) -> Vec<(u32, Self::Pixel)> {
        vec![(42, self.first())]
    }
}
struct Image<P>(P);
impl<P: Copy> Image<P> {
    fn pixels(&self) -> Vec<P> {
        vec![self.0]
    }
}
impl<P: Copy> View for Image<P> {
    type Pixel = P;
    fn first(&self) -> P {
        self.0
    }
}
fn test<I: View<Pixel = P>, P>(image: &I) -> P {
    for (x, y) in image.pixels() {
        return y;
    }
    panic!()
}
fn main() {
    println!("{}", test(&Image(10u8)));
}
