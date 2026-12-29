// `Self::from_f32(x)` in a trait's default method, instantiated for a number that another trait gives an associated
// fn of the name too (num-traits' `FromPrimitive::from_f32` beside exr's `Data::from_f32`): the default method's own
// trait's fn, as rustc resolves `Self::` there by the trait's `Self: Data`
pub trait FromPrimitive: Sized {
    fn from_f32(n: f32) -> Option<Self>;
}
impl FromPrimitive for f32 {
    fn from_f32(n: f32) -> Option<f32> {
        Some(n + 100.0)
    }
}
impl FromPrimitive for u32 {
    fn from_f32(n: f32) -> Option<u32> {
        Some(n as u32 + 100)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct W(f32);
impl FromPrimitive for W {
    fn from_f32(n: f32) -> Option<W> {
        Some(W(n + 100.0))
    }
}
pub trait Data: Sized + Copy {
    fn from_f32(f: f32) -> Self;
    fn twice(self) -> Self;
    fn from_f32s(from: &[f32], to: &mut [Self]) {
        for (from, to) in from.iter().zip(to.iter_mut()) {
            *to = Self::twice(Self::from_f32(*from));
        }
    }
}
impl Data for f32 {
    fn from_f32(f: f32) -> f32 {
        f * 2.0
    }
    fn twice(self) -> f32 {
        self + self
    }
}
impl Data for u32 {
    fn from_f32(f: f32) -> u32 {
        f as u32 * 3
    }
    fn twice(self) -> u32 {
        self * 2
    }
}
impl Data for W {
    fn from_f32(f: f32) -> W {
        W(f * 5.0)
    }
    fn twice(self) -> W {
        W(self.0 * 2.0)
    }
}
fn main() {
    let mut a = [0f32; 2];
    f32::from_f32s(&[1.0, 2.0], &mut a);
    let mut b = [0u32; 2];
    <u32 as Data>::from_f32s(&[1.0, 2.0], &mut b);
    let mut w = [W(0.0); 1];
    W::from_f32s(&[1.0], &mut w);
    println!("{a:?} {b:?} {w:?}");
    println!("{:?} {:?} {:?}", <f32 as FromPrimitive>::from_f32(1.0), <u32 as FromPrimitive>::from_f32(1.0), <f32 as Data>::from_f32(1.5));
}
