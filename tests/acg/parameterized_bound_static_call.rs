trait CastInto<T>: Copy { fn cast(self) -> T; }
trait CastFrom<T: Copy>: Copy { fn convert(value: T) -> Self; }

impl<T: Copy, U: CastInto<T>> CastFrom<U> for T {
    fn convert(value: U) -> Self { value.cast() }
}
impl CastInto<f32> for i32 {
    fn cast(self) -> f32 { self as f32 + 10.0 }
}
impl CastInto<f32> for i8 {
    fn cast(self) -> f32 { self as f32 + 20.0 }
}

trait Signed { type Bits: Copy; }
impl Signed for f32 { type Bits = i32; }

fn convert<F>(value: F::Bits) -> (F, F)
where
    F: Signed + CastFrom<F::Bits> + CastFrom<i8>,
{
    (F::convert(value), F::convert(7i8))
}

fn main() {
    let (projected, fixed) = convert::<f32>(5);
    println!("{} {}", projected, fixed);
}
