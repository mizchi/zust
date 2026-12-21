trait FromPrimitive<C> {
    fn from_primitive(v: C) -> Self;
}
impl<T> FromPrimitive<T> for T {
    fn from_primitive(v: T) -> T {
        v
    }
}
impl FromPrimitive<f32> for u8 {
    fn from_primitive(f: f32) -> Self {
        f as u8
    }
}
impl FromPrimitive<u16> for u8 {
    fn from_primitive(f: u16) -> Self {
        f as u8
    }
}
impl FromPrimitive<u8> for f32 {
    fn from_primitive(f: u8) -> Self {
        f as f32
    }
}
fn map_channel<F: Copy, T: FromPrimitive<F>>(x: F) -> T {
    let f = <T as FromPrimitive<F>>::from_primitive;
    f(x)
}
fn main() {
    println!(
        "{} {} {} {}",
        map_channel::<u8, u8>(1),
        map_channel::<u16, u8>(2),
        map_channel::<f32, u8>(3.),
        map_channel::<u8, f32>(4)
    );
}
