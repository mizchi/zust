trait Larger {
    type Big: Default;
}
impl Larger for u8 {
    type Big = u32;
}
trait Pixel {
    type Val;
}
struct Luma(u8);
impl Pixel for Luma {
    type Val = u8;
}
struct Sum<S: Larger>(S::Big);
impl<S: Larger> Sum<S> {
    fn zeroed() -> Self {
        Sum(S::Big::default())
    }
    fn add<P: Pixel<Val = S>>(&mut self, p: P) {
        let _ = p;
    }
}
trait View {
    type Pixel: Pixel;
    fn get(&self, x: u32) -> Self::Pixel;
}
struct Image;
impl Image {
    fn get(&self, x: u32) -> &Luma {
        &Luma(1)
    }
}
impl View for Image {
    type Pixel = Luma;
    fn get(&self, x: u32) -> Luma {
        Luma(x as u8)
    }
}
fn test<I: View<Pixel = P>, P: Pixel<Val = S>, S: Larger>(img: &I) {
    let mut sum = Sum::zeroed();
    for x in 0..2 {
        let p = img.get(x);
        sum.add(p);
    }
}
fn main() {
    test(&Image);
    println!("ok");
}
